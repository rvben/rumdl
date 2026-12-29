//! A model of how Python-Markdown's block parser reads lists.
//!
//! Python-Markdown is not CommonMark: it splits a document at blank lines into
//! blocks, then hands each block to the first processor that claims it. For
//! lists the relevant processors are the indent processor (deeper blocks
//! belong to the open item), the code processor (four columns of indent with no
//! open item), and the ordered/unordered list processors (which split a block
//! into items and parse each item recursively). The tree they build decides
//! which item owns a line and whether the line is a paragraph or code.
//!
//! This module ports that control flow over a small arena tree and reports, per
//! source line, what the parser made of it. A rewrite that moves a line between
//! owners is harmless as long as every line keeps its kind and every paragraph
//! keeps its lines; a rewrite that turns prose into code, a marker into text or
//! merges two paragraphs changes the document. [`differing_regions`] compares
//! two texts line by line so a fixer can refuse such a rewrite.
//!
//! For directive checks the model also enters blockquotes and admonition bodies.
//! For list rewrite comparisons only list handling is modelled. Headers, quotes, rules, references and the
//! MkDocs extensions are read as ordinary paragraph text, identically before
//! and after a rewrite.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use crate::utils::pymdown_blocks::{
    BlockTracker, is_block_close, is_block_open, is_paragraph_break, opens_block_after_label,
};

const TAB: usize = 4;
const MAX_DEPTH: usize = 160;
/// Upper bound on the summed squared indentation the model will parse.
const MAX_INDENT_WORK: usize = 100_000_000;

/// What one parser step made of a source line. A line can carry several: the
/// marker of an item, then the paragraph its text became.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Leaf {
    Marker,
    Para(usize),
    Code(usize),
    Heading(usize),
}

#[derive(Clone, Copy)]
struct Ln<'a> {
    idx: usize,
    text: &'a str,
}

type Block<'a> = Vec<Ln<'a>>;

/// The blocks still to be parsed in a container. What is left of one after its first
/// lines are parsed goes back to the front without being copied.
type Blocks<'b, 'a> = VecDeque<&'b [Ln<'a>]>;

/// Per kind of line, the source line above which a container has none left. The text
/// of the lines in it stays the same, so they are not searched again for each block
/// that they are split into. The other kinds are looked for only where the rest of the
/// block is parsed at once.
#[derive(Default)]
struct Searched {
    marker: usize,
    /// Outside and in an open PyMdown block.
    admonition: [usize; 2],
    heading: usize,
    rule: usize,
}

/// The first line of a block that `is_match` accepts, where no line above the source
/// line `searched` is one.
fn search(block: &[Ln<'_>], searched: &mut usize, is_match: impl Fn(&str) -> bool) -> Option<usize> {
    let start = block.partition_point(|line| line.idx < *searched);
    let at = block[start..].iter().position(|line| is_match(line.text));
    let at = at.map(|at| start + at);
    if let Some(end) = at.map_or_else(|| block.last().map(|line| line.idx + 1), |at| Some(block[at].idx)) {
        *searched = end.max(*searched);
    }
    at
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tag {
    Root,
    Quote,
    Admonition,
    Footnote,
    List,
    Li,
    Dl,
    Dd,
    Boundary,
    P,
    Pre,
}

impl Tag {
    /// Whether an indented block can go into this element, which `definitions` widens to a
    /// definition.
    fn is_item(self, definitions: bool) -> bool {
        self == Self::Li || definitions && self == Self::Dd
    }

    /// Whether this element holds the items of [`Self::is_item`].
    fn is_list(self, definitions: bool) -> bool {
        self == Self::List || definitions && self == Self::Dl
    }
}

struct Node {
    tag: Tag,
    parent: Option<usize>,
    children: Vec<usize>,
    /// Leaf id of text held directly in the element (a tight list item).
    text: Option<usize>,
    /// Leaf id of text following the element inside its parent.
    tail: Option<usize>,
    /// For a list: whether it renders as an ordered list.
    ordered: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    List,
    LooseList,
    Detabbed,
    Container,
}

/// PyMdown block markers at a container margin.
struct BlockMarkers<'a> {
    source: &'a Source<'a>,
    /// Per source line, the number of the HTML element that holds it. Empty in a
    /// document without block HTML.
    elements: &'a [usize],
    /// Per source line, whether it is a marker.
    lines: Vec<bool>,
    /// Per source line, whether the lines from here on are in a block, where
    /// that can change.
    inside: Vec<Option<bool>>,
    /// Per source line, whether the block around the lines above ends with its
    /// container. The line itself can open the next one.
    ends_above: Vec<bool>,
    /// Per source line, the paragraph it is in.
    paragraphs: Vec<usize>,
    /// The paragraph of the last marker.
    paragraph: usize,
    open: OpenBlocks,
    /// The blocks left open in the footnote read last.
    left_in_note: Option<OpenBlocks>,
}

/// The blocks open after the last marker.
#[derive(Default)]
struct OpenBlocks {
    tracker: BlockTracker,
    /// Where each of them is opened.
    places: Vec<BlockPlace>,
    /// The indices of the places whose lines have a quote marker, like the opening
    /// marker of the block.
    quoted: Vec<usize>,
    /// The footnote being read is in a block itself.
    around_note: bool,
}

struct BlockPlace {
    /// The container that holds the block.
    container: usize,
    /// The number of the HTML element around the opening marker.
    element: usize,
    /// That element is closed.
    is_left: bool,
    /// The source line of the opening marker.
    line: usize,
}

impl OpenBlocks {
    fn hold_lines(&self) -> bool {
        self.around_note || self.quoted.len() < self.places.len()
    }

    /// Drop the places of the blocks that are closed.
    fn drop_closed(&mut self) {
        let depth = self.tracker.depth();
        self.places.truncate(depth);
        while self.quoted.pop_if(|&mut place| place >= depth).is_some() {}
    }
}

impl<'a> BlockMarkers<'a> {
    fn new(source: &'a Source<'a>, elements: &'a [usize]) -> Self {
        let mut paragraph = 0;
        let paragraphs = source.lines.iter().enumerate().map(|(idx, line)| {
            if (is_paragraph_break(line) || is_html_placeholder(line)) && !source.fence_inside.contains(&idx) {
                paragraph += 1;
            }
            paragraph
        });
        Self {
            source,
            elements,
            lines: vec![false; source.lines.len()],
            inside: vec![None; source.lines.len()],
            ends_above: vec![false; source.lines.len()],
            paragraphs: paragraphs.collect(),
            paragraph: 0,
            open: OpenBlocks::default(),
            left_in_note: None,
        }
    }

    /// The first line that opens or closes a block. PyMdown reads a marker up to
    /// three columns into its container. One closes only a block that is opened in
    /// the container being read or farther in, which `holds` tells.
    fn find(&mut self, block: &[Ln<'_>], searched: &mut usize, holds: impl Fn(usize) -> bool) -> Option<usize> {
        let is_marker = |text: &str| leading_spaces(text) < TAB && (is_block_open(text) || is_block_close(text));
        let start = search(block, searched, is_marker)?;
        let at = block[start..].iter().position(|line| {
            if !is_marker(line.text) {
                return false;
            }
            let element = self.elements.get(line.idx).copied().unwrap_or_default();
            self.open.tracker.enter_element(element);
            let paragraph = self.paragraphs[line.idx];
            if paragraph != self.paragraph {
                self.open.tracker.end_paragraph();
                self.paragraph = paragraph;
            }
            if is_block_close(line.text) {
                let owner = self.open.tracker.owner(line.text);
                owner.is_some_and(|idx| holds(self.open.places[idx].container))
            } else {
                self.open.tracker.takes(line.text)
            }
        })?;
        Some(start + at)
    }

    /// Note a marker in a container, with the lines below it that can hold its options.
    fn mark(&mut self, container: usize, marker: &Ln<'_>, below: &[Ln<'_>]) {
        self.lines[marker.idx] = true;
        self.open
            .tracker
            .process_marker(marker.text, below.iter().map(|line| line.text));
        if is_block_open(marker.text) {
            let raw = self.source.lines[marker.idx];
            if self
                .open
                .places
                .last()
                .is_some_and(|around| around.container != container)
            {
                // The blocks around this container do not read its paragraphs.
                self.open.tracker.end_paragraph();
            }
            if !is_block_open(raw) && !opens_block_after_label(raw) {
                self.open.quoted.push(self.open.places.len());
            }
            self.open.places.push(BlockPlace {
                container,
                element: self.elements.get(marker.idx).copied().unwrap_or_default(),
                is_left: false,
                line: marker.idx,
            });
        }
        self.open.drop_closed();
        self.inside[marker.idx] = Some(self.open.hold_lines());
    }

    /// Start on the body of a footnote, which has its first text at a line, and return
    /// the blocks around it. The renderer reads notes after the rest of the document,
    /// so a note neither closes a block around it nor leaves one open below it. It reads
    /// them one after another into the same element, so a block left open in a note
    /// goes on in the next.
    fn enter_note(&mut self, note: usize, first: Option<usize>) -> OpenBlocks {
        let mut open = self.left_in_note.take().unwrap_or_default();
        open.around_note = self.open.hold_lines();
        if let Some(container) = open.places.first().map(|place| place.container) {
            for place in open.places.iter_mut().filter(|place| place.container == container) {
                place.container = note;
            }
            open.tracker.end_paragraph();
            if let Some(first) = first {
                self.inside[first] = Some(open.hold_lines());
            }
        }
        std::mem::replace(&mut self.open, open)
    }

    /// Return to the blocks around a footnote that has its last text at a line.
    fn leave_note(&mut self, note: usize, around: OpenBlocks, last: Option<usize>) {
        let open = std::mem::replace(&mut self.open, around);
        if let Some(outermost) = open.places.first() {
            // One left open in a container inside the note ends with it.
            if outermost.container == note {
                self.left_in_note = Some(open);
            }
            if let Some(last) = last {
                self.update_below(last);
            }
        }
    }

    /// Go on at a line below a container that is in no block itself. The renderer
    /// looks for an open block only in what it read last, so one left open in the
    /// container ends.
    fn leave_container(&mut self, line: usize) {
        if !self.open.places.is_empty() {
            self.open.tracker = BlockTracker::default();
            self.open.drop_closed();
            self.update_from(line);
        }
    }

    /// Go on below a quote that has its last text at a line. A block left open in it
    /// takes the lines there, which have no quote marker.
    fn leave_quote(&mut self, last: usize) {
        if !self.open.quoted.is_empty() {
            self.open.quoted.clear();
            self.update_below(last);
        }
    }

    /// Note whether the lines below a line are in a block.
    fn update_below(&mut self, last: usize) {
        let below = (last + 1..self.inside.len()).find(|idx| !self.source.fence_inside.contains(idx));
        if let Some(below) = below {
            self.update_from(below);
        }
    }

    /// Note whether the lines from a line on are in a block when a container ends
    /// above it.
    fn update_from(&mut self, line: usize) {
        let holds = self.open.hold_lines();
        self.inside[line] = Some(holds);
        self.ends_above[line] = !holds;
    }
}

struct Parser<'s> {
    /// Source lines with a block opener at the margin of their rendered container.
    directive_lines: Option<Vec<bool>>,
    bodies: Option<Vec<BodyLine>>,
    block_markers: Option<BlockMarkers<'s>>,
    nodes: Vec<Node>,
    state: Vec<State>,
    /// The parents where an open block takes the rest of the text, innermost last.
    direct_parents: Vec<usize>,
    kinds: Vec<Vec<Leaf>>,
    /// Per line, the text a code block holds for it after de-indenting.
    code_text: Vec<Option<String>>,
    /// Per line that starts a list item, the list the item was added to and
    /// whether that list renders as ordered.
    line_list: Vec<Option<(usize, bool)>>,
    next_id: usize,
    budget: usize,
    depth: usize,
    overrun: bool,
}

fn leading_spaces(text: &str) -> usize {
    text.bytes().take_while(|&b| b == b' ').count()
}

/// The underline starts at the container margin. Python-Markdown
/// determines the heading level from the first marker.
pub(crate) fn setext_marker(text: &str) -> bool {
    let underline = text.trim_end_matches(' ');
    !underline.is_empty() && underline.bytes().all(|b| matches!(b, b'=' | b'-'))
}

/// Setext takes priority over a rule and only matches the first
/// two lines. A rule can split a block at any later line.
fn body_boundary(lines: &[Ln<'_>], searched: &mut usize) -> Option<(usize, usize)> {
    if lines.get(1).is_some_and(|line| setext_marker(line.text)) {
        return Some((0, 2));
    }
    let at = search(lines, searched, |line| {
        let text = line.trim_matches(' ');
        leading_spaces(line) < TAB && is_thematic_break(text) && !text.contains("   ")
    })?;
    Some((at, at + 1))
}

/// The definition processor consumes up to three spaces on each
/// side of the colon. Further padding belongs to the definition body.
pub(crate) fn definition_body(text: &str) -> Option<&str> {
    let indent = leading_spaces(text);
    if indent >= TAB {
        return None;
    }
    let rest = text[indent..].strip_prefix(": ")?;
    Some(&rest[leading_spaces(rest).min(2)..])
}

/// Whether a line is the header of an admonition or a content tab. An open PyMdown
/// block takes a line that is almost an admonition header as text, so there the header
/// has to be one the renderer accepts.
fn is_admonition_opener(text: &str, in_block: bool) -> bool {
    use crate::utils::mkdocs_admonitions::{is_admonition_start, opens_admonition};
    match text.as_bytes().first() {
        Some(b'!' | b'?') => is_admonition_start(text) && (!in_block || opens_admonition(text)),
        Some(b'=') => crate::utils::mkdocs_tabs::opens_tab(text),
        _ => false,
    }
}

/// The text after a footnote's label.
fn footnote_body(text: &str) -> Option<&str> {
    let indent = leading_spaces(text);
    if indent >= TAB {
        return None;
    }
    let (_, body) = text[indent..].strip_prefix("[^")?.split_once(']')?;
    Some(body.strip_prefix(':')?.trim_start_matches(' '))
}

/// Python-Markdown strips one quote marker and at most one space per nesting level.
fn quote_content(text: &str) -> Option<&str> {
    let indent = leading_spaces(text);
    if indent >= TAB {
        return None;
    }
    let after = text[indent..].strip_prefix('>')?;
    Some(after.strip_prefix(' ').unwrap_or(after))
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// Length of the marker at the start of `rest` (`1.`, `-`, `*`, `+`), when
/// `ordered_ok`/`bullet_ok` allow that kind.
fn marker_len(rest: &str, ordered_ok: bool, bullet_ok: bool) -> Option<usize> {
    let bytes = rest.as_bytes();
    match bytes.first()? {
        b'*' | b'+' | b'-' if bullet_ok => Some(1),
        b'0'..=b'9' if ordered_ok => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            (bytes.get(digits) == Some(&b'.')).then_some(digits + 1)
        }
        _ => None,
    }
}

/// A complete marker word at a possible item boundary.
pub(crate) fn is_marker(word: &str) -> bool {
    marker_len(word, true, true) == Some(word.len())
}

/// `^[ ]{min,max}<marker>[ ]+(.*)`: the text after the marker's spaces.
fn item_match(text: &str, min: usize, max: usize, ordered_ok: bool, bullet_ok: bool) -> Option<&str> {
    let indent = leading_spaces(text);
    if indent < min || indent > max {
        return None;
    }
    let rest = &text[indent..];
    let len = marker_len(rest, ordered_ok, bullet_ok)?;
    let after = &rest[len..];
    let spaces = leading_spaces(after);
    (spaces > 0).then(|| &after[spaces..])
}

/// The item body after up to three spaces of indentation and a list marker.
fn child_match(text: &str) -> Option<&str> {
    item_match(text, 0, TAB - 1, true, true)
}

fn indent_item_match(text: &str) -> bool {
    item_match(text, TAB, TAB * 2 - 1, true, true).is_some()
}

fn olist_test(block: &[Ln<'_>]) -> bool {
    block
        .first()
        .is_some_and(|l| item_match(l.text, 0, TAB - 1, true, false).is_some())
}

fn ulist_test(block: &[Ln<'_>]) -> bool {
    block
        .first()
        .is_some_and(|l| item_match(l.text, 0, TAB - 1, false, true).is_some())
}

fn starts_with_tab(block: &[Ln<'_>]) -> bool {
    block.first().is_some_and(|l| l.text.starts_with("    "))
}

/// `"\n".join(block)` is not empty.
fn joined_nonempty(block: &[Ln<'_>]) -> bool {
    block.len() > 1 || block.first().is_some_and(|l| !l.text.is_empty())
}

/// `text.split("\n\n")` over lines, keeping each line's source index.
fn split_blocks_joined<'b, 'a>(lines: &'b [Ln<'a>]) -> Blocks<'b, 'a> {
    let mut joined = String::new();
    let mut offsets = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            joined.push('\n');
        }
        offsets.push(joined.len());
        joined.push_str(line.text);
    }
    let mut out = VecDeque::new();
    let mut start = 0;
    let mut next_line = 0;
    loop {
        let (end, next) = match joined[start..].find("\n\n") {
            Some(p) => (start + p, Some(start + p + 2)),
            None => (joined.len(), None),
        };
        let first = next_line + offsets[next_line..].partition_point(|&offset| offset < start);
        next_line = first + offsets[first..].partition_point(|&offset| offset <= end);
        out.push_back(&lines[first..next_line]);
        match next {
            Some(n) => start = n,
            None => break,
        }
    }
    out
}

/// Split on non-overlapping pairs of line separators without joining the
/// block. Exactly one empty line separates the blocks; extra empty lines retain
/// Python-Markdown's original leading-empty-block behavior.
fn split_blocks<'b, 'a>(lines: &'b [Ln<'a>]) -> Blocks<'b, 'a> {
    // Source normally contains physical lines. Preserve the old reading for an
    // internal caller supplying a line containing its own separator.
    if lines.iter().any(|line| line.text.contains('\n')) {
        return split_blocks_joined(lines);
    }
    let mut out = VecDeque::new();
    let mut start = 0;
    let mut at = 1;
    while at + 1 < lines.len() {
        if lines[at].text.is_empty() {
            out.push_back(&lines[start..at]);
            start = at + 1;
            at += 2;
        } else {
            at += 1;
        }
    }
    out.push_back(&lines[start..]);
    out
}

/// Remove `columns` of indent from the leading lines that have it; blank lines
/// pass; stop at the first other line. Returns (taken, rest).
fn detab<'a, 'b>(block: &'b [Ln<'a>], columns: usize) -> (Block<'a>, &'b [Ln<'a>]) {
    let is_inside = |line: &Ln<'_>| leading_spaces(line.text) >= columns;
    let end = block.iter().position(|line| !is_inside(line) && !is_blank(line.text));
    let (taken, rest) = block.split_at(end.unwrap_or(block.len()));
    let taken = taken.iter().map(|line| Ln {
        idx: line.idx,
        text: if is_inside(line) { &line.text[columns..] } else { "" },
    });
    (taken.collect(), rest)
}

fn loose_detab<'a>(block: &[Ln<'a>], level: usize) -> Block<'a> {
    let pad = TAB * level;
    block
        .iter()
        .map(|&l| {
            if leading_spaces(l.text) >= pad {
                Ln {
                    idx: l.idx,
                    text: &l.text[pad..],
                }
            } else {
                l
            }
        })
        .collect()
}

impl<'s> Parser<'s> {
    fn new(total_lines: usize) -> Self {
        Parser {
            directive_lines: None,
            bodies: None,
            block_markers: None,
            nodes: vec![Node {
                tag: Tag::Root,
                parent: None,
                children: Vec::new(),
                text: None,
                tail: None,
                ordered: false,
            }],
            state: Vec::new(),
            direct_parents: Vec::new(),
            kinds: vec![Vec::new(); total_lines],
            code_text: vec![None; total_lines],
            line_list: vec![None; total_lines],
            next_id: 0,
            budget: 64 * total_lines + 4096,
            depth: 0,
            overrun: false,
        }
    }

    fn is_state(&self, s: State) -> bool {
        self.state.last() == Some(&s)
    }

    fn fresh_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    fn sub_element(&mut self, parent: usize, tag: Tag) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            tag,
            parent: Some(parent),
            children: Vec::new(),
            text: None,
            tail: None,
            ordered: false,
        });
        self.nodes[parent].children.push(id);
        id
    }

    /// Only the callers that ask for block markers or directive openers expect
    /// lines from footnotes.
    fn reads_footnotes(&self) -> bool {
        self.block_markers.is_some() || (self.directive_lines.is_some() && self.bodies.is_none())
    }

    /// A node and the nodes around it, innermost first.
    fn ancestors(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(node), |&node| self.nodes[node].parent)
    }

    /// The first line that opens or closes a block in a container.
    fn find_block_marker(&mut self, parent: usize, block: &[Ln<'_>], searched: &mut usize) -> Option<usize> {
        let mut markers = self.block_markers.take()?;
        let at = markers.find(block, searched, |container| {
            self.ancestors(container).any(|node| node == parent)
        });
        self.block_markers = Some(markers);
        at
    }

    /// The source line that opens the innermost open PyMdown block. A line that is no
    /// marker or admonition stays so while that block is the innermost one: a block
    /// opened and closed inside it only leaves fewer markers that close one.
    fn innermost_block(&self) -> Option<usize> {
        let markers = self.block_markers.as_ref()?;
        markers.open.places.last().map(|place| place.line)
    }

    fn last_child(&self, parent: usize) -> Option<usize> {
        self.nodes[parent].children.last().copied()
    }

    fn tag(&self, node: usize) -> Tag {
        self.nodes[node].tag
    }

    fn record(&mut self, block: &[Ln<'_>], leaf: impl Fn(&Ln<'_>) -> Option<Leaf>) {
        for line in block {
            if let Some(l) = leaf(line)
                && let Some(slot) = self.kinds.get_mut(line.idx)
            {
                slot.push(l);
            }
        }
    }

    /// Parse the lines above a heading, a rule or an admonition.
    fn parse_above(&mut self, parent: usize, above: Blocks<'_, '_>, line: usize) {
        self.parse_blocks(parent, above);
        self.end_left_blocks(parent, line);
    }

    /// Start an element of the parent at a line. A block left open in a list item above
    /// or a closed HTML element ends there, unless it took text next to the item or
    /// around this parent.
    fn end_left_blocks(&mut self, parent: usize, line: usize) {
        let innermost = self
            .block_markers
            .as_ref()
            .and_then(|markers| markers.open.places.last());
        let is_left = innermost.is_some_and(|place| {
            self.ancestors(parent)
                .all(|node| (place.is_left || node != place.container) && !self.direct_parents.contains(&node))
        });
        if is_left && let Some(markers) = &mut self.block_markers {
            markers.leave_container(line);
        }
    }

    fn parse_chunk(&mut self, parent: usize, block: &[Ln<'_>]) {
        let blocks = split_blocks(block);
        self.parse_blocks(parent, blocks);
    }

    fn parse_blocks(&mut self, parent: usize, mut blocks: Blocks<'_, '_>) {
        if self.depth >= MAX_DEPTH {
            self.overrun = true;
            return;
        }
        self.depth += 1;
        // Once an open block takes text here, it takes the rest directly too, without
        // the indentation of a list around it being removed.
        let mut is_direct = false;
        let mut searched = Searched::default();
        let outer_parents = self.direct_parents.len();
        let first = blocks.iter().copied().flatten().next();
        let mut element = first.map_or(0, |line| self.element_around(line.idx));
        // The elements around that one, with what counted when it was entered.
        let mut outer_elements = Vec::new();
        while let Some(&front) = blocks.front() {
            if self.overrun || self.budget == 0 {
                self.overrun = true;
                break;
            }
            self.budget -= 1;
            // The renderer reads an HTML element with Markdown on its own. Text that a
            // block took in the element counts no more below it.
            if let Some(line) = front.first().map(|line| line.idx) {
                let around = self.element_around(line);
                while around < element {
                    let (outer, was_direct, was_held) = outer_elements.pop().unwrap_or_default();
                    element = outer;
                    is_direct = was_direct;
                    self.direct_parents.truncate(outer_parents);
                    if was_held {
                        self.direct_parents.push(parent);
                    }
                }
                self.leave_elements(around);
                if around > element {
                    outer_elements.push((element, is_direct, self.direct_parents.len() > outer_parents));
                    element = around;
                }
            }
            if front.first().is_some_and(|line| line.text == ELEMENT_PLACEHOLDER) {
                let line = front[0].idx;
                self.end_left_blocks(parent, line);
            }
            let blank = !joined_nonempty(front);
            let leading_empty = front.len() >= 2 && front[0].text.is_empty();
            if blank || leading_empty {
                self.run_empty(&mut blocks);
            } else if self.directive_lines.is_some()
                && let Some(at) = self.find_admonition(front, &mut searched.admonition)
            {
                self.run_admonition(parent, &mut blocks, at, &mut searched.admonition);
            } else if !(is_direct && self.in_literal_block())
                && self.directive_lines.is_some()
                && starts_with_tab(front)
                && let Some(container) = self
                    .last_child(parent)
                    .filter(|&node| self.tag(node) == Tag::Admonition)
            {
                let body = blocks.pop_front().unwrap_or_default();
                let after = self.parse_admonition_body(container, body);
                if !after.is_empty() {
                    blocks.push_front(after);
                }
            } else if !(is_direct && self.in_literal_block()) && self.indent_test(parent, front) {
                self.run_indent(parent, &mut blocks);
            } else if let Some(at) = self.find_block_marker(parent, front, &mut searched.marker) {
                self.run_block_marker(parent, &mut blocks, at, &mut searched.marker);
                is_direct = false;
                self.direct_parents.truncate(outer_parents);
                if self.opened_block_in(parent) {
                    self.direct_parents.push(parent);
                }
            } else {
                if !is_direct && self.in_block() {
                    is_direct = true;
                    self.direct_parents.push(parent);
                }
                self.parse_text(parent, &mut blocks, &mut searched);
            }
        }
        self.direct_parents.truncate(outer_parents);
        self.depth -= 1;
    }

    /// Parse a block that belongs to no container above it and holds no PyMdown marker.
    fn parse_text(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, searched: &mut Searched) {
        let Some(&front) = blocks.front() else { return };
        if self.in_literal_block() {
            // Literal content opens no list or other container.
            blocks.pop_front();
        } else if starts_with_tab(front) {
            self.run_code(parent, blocks);
        } else if let Some(at) = search(front, &mut searched.heading, |text| text.starts_with('#')) {
            self.run_header(parent, blocks, at, &mut searched.heading);
        } else if self.directive_lines.is_some()
            && let Some(boundary) = body_boundary(front, &mut searched.rule)
        {
            self.run_boundaries(parent, blocks, boundary, &mut searched.rule);
        } else if olist_test(front) || ulist_test(front) {
            self.run_list(parent, blocks);
        } else if self.directive_lines.is_some()
            && let Some(at) = front.iter().position(|l| definition_body(l.text).is_some())
            && (at > 0 || self.last_child(parent).is_some())
        {
            self.run_definition(parent, blocks, at);
        } else if self.directive_lines.is_some()
            && let Some(at) = front.iter().position(|l| quote_content(l.text).is_some())
        {
            self.run_quote(parent, blocks, at);
        } else if self.reads_footnotes()
            && let Some(at) = front.iter().position(|line| footnote_body(line.text).is_some())
        {
            self.run_footnote(parent, blocks, at);
        } else {
            self.run_paragraph(parent, blocks);
        }
    }

    /// A PyMdown block marker splits its block. The lines after it start a block
    /// of their own, which can open a list or an admonition. Successive markers
    /// are read without copying the lines below each of them. An indented suffix
    /// that belongs to an item must go through the indent processors first.
    fn run_block_marker(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, mut at: usize, searched: &mut usize) {
        let mut lines = blocks.pop_front().unwrap_or_default();
        loop {
            if at > 0 {
                self.parse_blocks(parent, VecDeque::from([&lines[..at]]));
            }
            self.sub_element(parent, Tag::Boundary);
            let marker = &lines[at];
            lines = &lines[at + 1..];
            if let Some(markers) = &mut self.block_markers {
                markers.mark(parent, marker, lines);
            }
            if lines.is_empty() {
                return;
            }
            if !self.indent_test(parent, lines)
                && let Some(next) = self.find_block_marker(parent, lines, searched)
            {
                at = next;
            } else {
                blocks.push_front(lines);
                return;
            }
        }
    }

    /// Advance over successive separators without copying or searching
    /// the remaining block for ATX headings and directives each time.
    /// An indented suffix must go through the indent processors first.
    fn run_boundaries(
        &mut self,
        parent: usize,
        blocks: &mut Blocks<'_, '_>,
        mut boundary: (usize, usize),
        searched: &mut usize,
    ) {
        let mut lines = blocks.pop_front().unwrap_or_default();
        loop {
            let (start, end) = boundary;
            if start > 0 {
                self.parse_above(parent, VecDeque::from([&lines[..start]]), lines[start].idx);
            }
            self.sub_element(parent, Tag::Boundary);
            lines = &lines[end..];
            let Some(first) = lines.first() else { return };
            if !first.text.is_empty()
                && !first.text.starts_with("    ")
                && let Some(next) = body_boundary(lines, searched)
            {
                boundary = next;
            } else {
                blocks.push_front(lines);
                return;
            }
        }
    }

    /// Each definition is a nested block. Its first line follows
    /// the marker and later blocks can continue inside the same item.
    /// Successive definitions are read without copying or searching the lines
    /// below each of them, as in `run_header`.
    fn run_definition(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, mut at: usize) {
        let mut lines = blocks.pop_front().unwrap_or_default();
        let innermost = self.innermost_block();
        loop {
            let first = Ln {
                idx: lines[at].idx,
                text: definition_body(lines[at].text).expect("matched definition marker"),
            };
            let tail = &lines[at + 1..];
            let lazy = tail.first().is_some_and(|l| {
                let indent = leading_spaces(l.text);
                indent < TAB && l.text.as_bytes().get(indent).is_some_and(|&b| b != b':')
            });
            let (body, rest) = if lazy {
                (tail.to_vec(), &[][..])
            } else {
                detab(tail, TAB)
            };
            let loose = at == 0 && self.last_child(parent).is_some_and(|c| self.tag(c) == Tag::P);
            if loose {
                self.nodes[parent].children.pop();
            }
            let list = match self.last_child(parent) {
                Some(c) if self.tag(c) == Tag::Dl => c,
                _ => self.sub_element(parent, Tag::Dl),
            };
            let loose = loose || (at == 0 && self.last_child(list).is_some_and(|dd| self.last_child(dd).is_some()));
            let item = self.sub_element(list, Tag::Dd);
            self.state.push(if loose { State::LooseList } else { State::List });
            let content: Block<'_> = std::iter::once(first).chain(body).collect();
            self.parse_blocks(item, VecDeque::from([content.as_slice()]));
            self.state.pop();
            if !joined_nonempty(rest) {
                return;
            }
            lines = rest;
            if self.innermost_block() == innermost
                && !lines.get(1).is_some_and(|line| setext_marker(line.text))
                && !olist_test(lines)
                && !ulist_test(lines)
                && let Some(next) = lines.iter().position(|line| definition_body(line.text).is_some())
            {
                at = next;
            } else {
                blocks.push_front(lines);
                return;
            }
        }
    }

    /// Consecutive quote blocks reuse their quote element, including the list it holds.
    fn run_quote(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, at: usize) {
        let (before, body) = blocks.pop_front().unwrap_or_default().split_at(at);
        let mut body = body.to_vec();
        self.parse_chunk(parent, before);
        let quote = match self.last_child(parent) {
            Some(node) if self.tag(node) == Tag::Quote => node,
            _ => self.sub_element(parent, Tag::Quote),
        };
        for line in &mut body {
            if let Some(content) = quote_content(line.text) {
                line.text = content;
            }
        }
        self.state.push(State::Container);
        self.parse_chunk(quote, &body);
        self.state.pop();
        if !self.ancestors(parent).any(|node| self.tag(node) == Tag::Quote)
            && let (Some(markers), Some(last)) = (&mut self.block_markers, body.last())
        {
            markers.leave_quote(last.idx);
        }
    }

    /// A footnote takes the rest of its block, up to the next footnote, and the
    /// indented blocks after it. Each line loses at most one level of indent, and
    /// the result is read on its own, outside the element holding the definition.
    fn run_footnote(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, at: usize) {
        let (before, definitions) = blocks.pop_front().unwrap_or_default().split_at(at);
        if joined_nonempty(before) {
            self.parse_blocks(parent, VecDeque::from([before]));
        }
        let mut notes: Vec<Block<'_>> = Vec::new();
        for &line in definitions {
            match (footnote_body(line.text), notes.last_mut()) {
                (None, Some(note)) => note.push(line),
                (body, _) => notes.push(vec![Ln {
                    idx: line.idx,
                    text: body.unwrap_or(line.text),
                }]),
            }
        }
        let last = notes.pop();
        for note in notes {
            self.parse_footnote(&[loose_detab(&note, 1)]);
        }
        let Some(last) = last else { return };
        let mut body = vec![loose_detab(&last, 1)];
        while let Some(&block) = blocks.front().filter(|block| starts_with_tab(block)) {
            blocks.pop_front();
            let next = block.iter().position(|line| footnote_body(line.text).is_some());
            let (block, rest) = block.split_at(next.unwrap_or(block.len()));
            body.push(loose_detab(block, 1));
            if !rest.is_empty() {
                blocks.push_front(rest);
                break;
            }
        }
        self.parse_footnote(&body);
    }

    fn parse_footnote(&mut self, body: &[Block<'_>]) {
        let body: Blocks<'_, '_> = body.iter().flat_map(|part| split_blocks(part)).collect();
        let note = self.nodes.len();
        self.nodes.push(Node {
            tag: Tag::Footnote,
            parent: None,
            children: Vec::new(),
            text: None,
            tail: None,
            ordered: false,
        });
        let first = body.iter().copied().flatten().map(|line| line.idx).min();
        let last = body.iter().copied().flatten().map(|line| line.idx).max();
        let around = self
            .block_markers
            .as_mut()
            .map(|markers| markers.enter_note(note, first));
        self.state.push(State::Container);
        self.parse_blocks(note, body);
        self.state.pop();
        if let (Some(markers), Some(around)) = (&mut self.block_markers, around) {
            markers.leave_note(note, around, last);
        }
    }

    /// Successive admonitions are read without copying the lines below each of them.
    fn run_admonition(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, mut at: usize, searched: &mut [usize; 2]) {
        let mut lines = blocks.pop_front().unwrap_or_default();
        // In a definition whose list is in a container, what follows an admonition directly
        // below text can be code, and so can the admonition once a blank line stands above
        // it. So it is no opener there.
        let definition = self.ancestors(parent).find(|&node| self.tag(node) == Tag::Dd);
        let in_nested_definition = definition.is_some_and(|node| self.ancestors(node).nth(3).is_some());
        let mut is_below_text = at > 0;
        loop {
            let header = lines[at].idx;
            if let Some(openers) = &mut self.directive_lines {
                openers[header] = !(in_nested_definition && is_below_text);
            }
            is_below_text = true;
            self.parse_above(parent, split_blocks(&lines[..at]), header);
            let container = self.sub_element(parent, Tag::Admonition);
            lines = self.parse_admonition_body(container, &lines[at + 1..]);
            let Some(first) = lines.first() else { return };
            if !first.text.is_empty()
                && let Some(next) = self.find_admonition(lines, searched)
            {
                at = next;
            } else {
                blocks.push_front(lines);
                return;
            }
        }
    }

    /// The first line that opens an admonition or a content tab.
    fn find_admonition(&self, block: &[Ln<'_>], searched: &mut [usize; 2]) -> Option<usize> {
        let in_block = self.in_block();
        search(block, &mut searched[usize::from(in_block)], |text| {
            is_admonition_opener(text, in_block)
        })
    }

    /// Parse the indented lines below a header and return the lines after them. Text that
    /// is indented far enough goes on in the last item or definition of the body.
    fn parse_admonition_body<'b, 'a>(&mut self, container: usize, body: &'b [Ln<'a>]) -> &'b [Ln<'a>] {
        let columns = body.first().map_or(0, |line| leading_spaces(line.text));
        let mut container = container;
        let mut margin = TAB;
        while columns >= margin + TAB
            && let Some(list) = self
                .last_child(container)
                .filter(|&child| self.tag(child).is_list(true))
            && let Some(item) = self.last_child(list)
        {
            container = item;
            margin += TAB;
        }
        let (inside, after) = detab(body, margin);
        if self.tag(container).is_item(true)
            && let Some(text) = self.nodes[container].text.take()
        {
            let paragraph = self.sub_element(container, Tag::P);
            self.nodes[paragraph].text = Some(text);
        }
        self.state.push(State::Container);
        self.parse_chunk(container, &inside);
        self.state.pop();
        after
    }

    fn run_empty(&mut self, blocks: &mut Blocks<'_, '_>) {
        let block = blocks.pop_front().unwrap_or_default();
        if let Some((_, rest)) = block.split_first()
            && joined_nonempty(rest)
        {
            blocks.push_front(rest);
        }
    }

    /// Definitions are looked for after PyMdown blocks are, so text that an open
    /// block holds keeps its indentation there.
    fn indent_test(&self, parent: usize, block: &[Ln<'_>]) -> bool {
        if !starts_with_tab(block) || self.is_state(State::Detabbed) {
            return false;
        }
        if self.continues_list(parent) {
            return true;
        }
        let last = self.last_child(parent).map(|child| self.tag(child));
        (self.tag(parent) == Tag::Dd || last == Some(Tag::Dl)) && !self.in_literal_block()
    }

    /// Whether a PyMdown block is open.
    fn in_block(&self) -> bool {
        self.block_markers
            .as_ref()
            .is_some_and(|markers| !markers.open.places.is_empty())
    }

    /// The number of the HTML element around a line. An element has a higher number
    /// than the one around it.
    fn element_around(&self, line: usize) -> usize {
        let elements = self.block_markers.as_ref().map_or(&[][..], |markers| markers.elements);
        elements.get(line).copied().unwrap_or_default()
    }

    /// Note that the elements numbered above one are closed.
    fn leave_elements(&mut self, outermost: usize) {
        if let Some(markers) = &mut self.block_markers {
            for place in markers.open.places.iter_mut().rev() {
                if place.element <= outermost {
                    break;
                }
                place.is_left = true;
            }
        }
    }

    /// Whether the innermost open PyMdown block is opened directly in a container.
    fn opened_block_in(&self, container: usize) -> bool {
        self.block_markers
            .as_ref()
            .and_then(|markers| markers.open.places.last())
            .is_some_and(|place| place.container == container)
    }

    /// Whether the innermost open PyMdown block holds text.
    fn in_literal_block(&self) -> bool {
        self.block_markers
            .as_ref()
            .is_some_and(|markers| markers.open.tracker.holds_text())
    }

    /// Whether an indented block in `parent` continues a list there. Such a block is taken in
    /// before the definitions are looked at, by a step that knows only lists, so it doesn't reach
    /// a definition inside an item.
    fn continues_list(&self, parent: usize) -> bool {
        let last = self.last_child(parent).map(|child| self.tag(child));
        self.tag(parent) == Tag::Li || last == Some(Tag::List)
    }

    fn get_level(&self, parent: usize, block: &[Ln<'_>], definitions: bool) -> (usize, usize) {
        let indent_level = block.first().map_or(0, |l| leading_spaces(l.text) / TAB);
        let mut level = usize::from(self.is_state(State::List));
        let mut parent = parent;
        while indent_level > level {
            match self.last_child(parent) {
                Some(child) if self.tag(child).is_list(definitions) || self.tag(child).is_item(definitions) => {
                    if self.tag(child).is_list(definitions) {
                        level += 1;
                    }
                    parent = child;
                }
                _ => break,
            }
        }
        (level, parent)
    }

    fn run_indent(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>) {
        let block = blocks.pop_front().unwrap_or_default();
        let definitions = !self.continues_list(parent);
        let (level, sibling) = self.get_level(parent, block, definitions);
        let block = loose_detab(block, level);
        self.state.push(State::Detabbed);
        if self.tag(parent).is_item(definitions) {
            match self.last_child(parent) {
                Some(c) if self.tag(c).is_list(definitions) => self.parse_blocks(c, VecDeque::from([block.as_slice()])),
                _ => self.parse_blocks(parent, VecDeque::from([block.as_slice()])),
            }
        } else if self.tag(sibling).is_item(definitions) {
            self.parse_blocks(sibling, VecDeque::from([block.as_slice()]));
        } else if let Some(li) = self.last_child(sibling).filter(|&c| self.tag(c).is_item(definitions)) {
            self.wrap_text(li);
            self.parse_chunk(li, &block);
        } else {
            let tag = if self.tag(sibling) == Tag::Dl { Tag::Dd } else { Tag::Li };
            let li = self.sub_element(sibling, tag);
            self.parse_blocks(li, VecDeque::from([block.as_slice()]));
        }
        self.state.pop();
    }

    /// Move an item's direct text into a leading paragraph.
    fn wrap_text(&mut self, li: usize) {
        if let Some(id) = self.nodes[li].text.take() {
            let p = self.nodes.len();
            self.nodes.push(Node {
                tag: Tag::P,
                parent: Some(li),
                children: Vec::new(),
                text: Some(id),
                tail: None,
                ordered: false,
            });
            self.nodes[li].children.insert(0, p);
        }
    }

    fn run_code(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>) {
        let sibling = self.last_child(parent);
        let block = blocks.pop_front().unwrap_or_default();
        let pre = match sibling {
            Some(s) if self.tag(s) == Tag::Pre => s,
            _ => self.sub_element(parent, Tag::Pre),
        };
        let (taken, rest) = detab(block, TAB);
        self.record(&taken, |l| (!is_blank(l.text)).then_some(Leaf::Code(pre)));
        for line in taken.iter().filter(|l| !is_blank(l.text)) {
            if let Some(lines) = &mut self.bodies {
                lines[line.idx] = BodyLine::Code;
            }
            if let Some(slot) = self.code_text.get_mut(line.idx) {
                *slot = Some(line.text.to_owned());
            }
        }
        if joined_nonempty(rest) {
            blocks.push_front(rest);
        }
    }

    fn get_items<'a>(&mut self, block: &[Ln<'a>]) -> Vec<Block<'a>> {
        let mut items: Vec<Block<'_>> = Vec::new();
        for &line in block {
            if let Some(content) = child_match(line.text) {
                if let Some(slot) = self.kinds.get_mut(line.idx) {
                    slot.push(Leaf::Marker);
                }
                items.push(vec![Ln {
                    idx: line.idx,
                    text: content,
                }]);
            } else if indent_item_match(line.text) {
                match items.last_mut() {
                    Some(last) if last[0].text.starts_with("    ") => last.push(line),
                    _ => items.push(vec![line]),
                }
            } else if let Some(last) = items.last_mut() {
                last.push(line);
            } else {
                items.push(vec![line]);
            }
        }
        items
    }

    fn note_list(&mut self, list: usize, item: &Block<'_>) {
        if let (Some(first), ordered) = (item.first(), self.nodes[list].ordered)
            && let Some(slot) = self.line_list.get_mut(first.idx)
        {
            *slot = Some((list, ordered));
        }
    }

    fn run_list(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>) {
        let block = blocks.pop_front().unwrap_or_default();
        let ordered = olist_test(block);
        let in_block = self.in_block();
        let mut items = self.get_items(block).into_iter();
        let sibling = self.last_child(parent);
        let lst = match sibling {
            Some(s) if self.tag(s) == Tag::List => {
                if let Some(&last_li) = self.nodes[s].children.last() {
                    self.wrap_text(last_li);
                    if let Some(lch) = self.last_child(last_li)
                        && let Some(id) = self.nodes[lch].tail.take()
                    {
                        let p = self.sub_element(last_li, Tag::P);
                        self.nodes[p].text = Some(id);
                    }
                }
                let li = self.sub_element(s, Tag::Li);
                self.state.push(State::LooseList);
                if let Some(first) = items.next() {
                    self.note_list(s, &first);
                    self.parse_blocks(li, VecDeque::from([first.as_slice()]));
                }
                self.state.pop();
                s
            }
            _ if self.tag(parent) == Tag::List => parent,
            _ => {
                let created = self.sub_element(parent, Tag::List);
                self.nodes[created].ordered = ordered;
                created
            }
        };
        self.state.push(State::List);
        for item in items {
            if item.first().is_some_and(|l| l.text.starts_with("    ")) {
                if let Some(last) = self.last_child(lst) {
                    self.parse_blocks(last, VecDeque::from([item.as_slice()]));
                }
            } else {
                if !in_block && let (Some(markers), Some(first)) = (&mut self.block_markers, item.first()) {
                    markers.leave_container(first.idx);
                }
                self.note_list(lst, &item);
                let li = self.sub_element(lst, Tag::Li);
                self.parse_blocks(li, VecDeque::from([item.as_slice()]));
            }
        }
        self.state.pop();
    }

    /// An ATX heading line splits its block: the lines before it are parsed
    /// first, the heading becomes its own element, and the lines after it are
    /// parsed as a block of their own. Successive headings are read without copying
    /// or searching the lines below each of them.
    fn run_header(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>, mut at: usize, searched: &mut usize) {
        let mut lines = blocks.pop_front().unwrap_or_default();
        loop {
            if at > 0 {
                self.parse_above(parent, VecDeque::from([&lines[..at]]), lines[at].idx);
            }
            let id = self.fresh_id();
            let heading = self.sub_element(parent, Tag::Boundary);
            self.nodes[heading].text = Some(id);
            self.record(&lines[at..=at], |_| Some(Leaf::Heading(id)));
            lines = &lines[at + 1..];
            let Some(first) = lines.first() else { return };
            if !first.text.is_empty()
                && !starts_with_tab(lines)
                && let Some(next) = search(lines, searched, |text| text.starts_with('#'))
            {
                at = next;
            } else {
                blocks.push_front(lines);
                return;
            }
        }
    }

    fn run_paragraph(&mut self, parent: usize, blocks: &mut Blocks<'_, '_>) {
        let block = blocks.pop_front().unwrap_or_default();
        if !block.iter().any(|l| !is_blank(l.text)) {
            return;
        }
        let id = if self.is_state(State::List) {
            match self.last_child(parent) {
                Some(sibling) => match self.nodes[sibling].tail {
                    Some(id) => id,
                    None => {
                        let id = self.fresh_id();
                        self.nodes[sibling].tail = Some(id);
                        id
                    }
                },
                None => match self.nodes[parent].text {
                    Some(id) => id,
                    None => {
                        let id = self.fresh_id();
                        self.nodes[parent].text = Some(id);
                        id
                    }
                },
            }
        } else {
            let id = self.fresh_id();
            let p = self.sub_element(parent, Tag::P);
            self.nodes[p].text = Some(id);
            id
        };
        if let Some(lines) = &mut self.directive_lines {
            for line in block {
                lines[line.idx] =
                    !line.text.starts_with("    ") && line.text.trim_start_matches(' ').starts_with("///");
            }
        }
        if let Some(lines) = &mut self.bodies {
            for line in block {
                lines[line.idx] = BodyLine::Paragraph {
                    first: block[0].idx,
                    len: line.text.len(),
                };
            }
        }
        self.record(block, |l| (!is_blank(l.text)).then_some(Leaf::Para(id)));
    }
}

/// A source line as the model reads it. `collapsed` lines (the inside of a
/// fenced block) are dropped, and the fence's opening line stands for the whole
/// block, as a fence extension replaces it with a placeholder before the block
/// parser runs.
pub(crate) struct Source<'a> {
    pub lines: &'a [&'a str],
    /// Line index of each fenced block's opening line.
    pub fence_openers: &'a BTreeSet<usize>,
    /// Lines that belong to a fenced block but are not its opener.
    pub fence_inside: &'a BTreeSet<usize>,
}

/// `line` with each tab expanded to the next stop of four columns, counted in
/// characters, as Python-Markdown expands the source before reading it.
pub(crate) fn expand_tabs(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut col = 0;
    for ch in line.chars() {
        if ch == '\t' {
            let pad = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', pad));
            col += pad;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

/// Length of the indentation and list markers in front of a fence opener, so
/// an opener written on an item's own line keeps the marker.
fn fence_prefix_len(text: &str) -> usize {
    let mut at = leading_spaces(text);
    loop {
        let rest = &text[at..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let marker = if digits > 0 && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
            digits + 1
        } else if matches!(rest.as_bytes().first(), Some(b'-' | b'*' | b'+')) {
            1
        } else {
            return at;
        };
        let spaces = rest[marker..].bytes().take_while(|&b| b == b' ').count();
        if spaces == 0 || rest[marker + spaces..].is_empty() {
            return at;
        }
        at += marker + spaces;
    }
}

/// The line that stands for a run of raw HTML in a `Source`.
pub(crate) const HTML_PLACEHOLDER: &str = "\u{2}html\u{3}";

/// The same for the opening tag of an element that is one of its own in the tree.
pub(crate) const ELEMENT_PLACEHOLDER: &str = "\u{2}element\u{3}";

/// The same for raw HTML that starts with an indented tag.
pub(crate) const INDENTED_HTML_PLACEHOLDER: &str = " \u{2}html\u{3}";

fn is_html_placeholder(line: &str) -> bool {
    matches!(line, HTML_PLACEHOLDER | INDENTED_HTML_PLACEHOLDER | ELEMENT_PLACEHOLDER)
}

fn preprocess<'a>(source: &Source<'a>, preserve_quote_margin: bool) -> Vec<(usize, Cow<'a, str>)> {
    let mut out: Vec<(usize, Cow<'a, str>)> = Vec::with_capacity(source.lines.len());
    for (idx, raw) in source.lines.iter().enumerate() {
        if source.fence_inside.contains(&idx) {
            continue;
        }
        let raw = raw.trim_end_matches('\r');
        let mut text = if raw.contains('\t') {
            Cow::Owned(expand_tabs(raw))
        } else {
            Cow::Borrowed(raw)
        };
        if source.fence_openers.contains(&idx) {
            let prefix = if preserve_quote_margin {
                text.find(['`', '~']).unwrap_or_else(|| fence_prefix_len(&text))
            } else {
                fence_prefix_len(&text)
            };
            text = Cow::Owned(format!("{}\u{2}fence\u{3}", &text[..prefix]));
        } else if idx > 0 && text.bytes().all(|b| b == b' ') {
            // Python-Markdown clears a whitespace-only line only when a newline
            // precedes it, so the first line of the document keeps its spaces.
            text = Cow::Borrowed("");
        }
        // Python-Markdown puts a blank line below the HTML it stashes, and one above
        // it unless the tag is indented. Raw HTML with an indented tag stays in the
        // paragraph above it, and in the list item that paragraph is in.
        if let Some((_, previous)) = out.last()
            && !previous.is_empty()
            && !text.is_empty()
            && (is_html_placeholder(previous) || (is_html_placeholder(&text) && text != INDENTED_HTML_PLACEHOLDER))
        {
            out.push((idx, Cow::Borrowed("")));
        }
        out.push((idx, text));
    }
    out
}

/// What the parser made of each source line.
struct LineModel {
    /// The leaves of each line.
    kinds: Vec<Vec<Leaf>>,
    /// The text a code block holds for each line after de-indenting.
    code_text: Vec<Option<String>>,
    /// How many list items enclose the line's paragraph or code, `None` for a
    /// line that holds neither (a blank line, a bare marker).
    item_depth: Vec<Option<usize>>,
    /// The list each item line was added to and whether it renders as ordered.
    line_list: Vec<Option<(usize, bool)>>,
}

impl<'s> Parser<'s> {
    /// The number of list items enclosing each paragraph and code leaf.
    fn leaf_depths(&self) -> (HashMap<usize, usize>, HashMap<usize, usize>) {
        let mut paras = HashMap::new();
        let mut codes = HashMap::new();
        let mut stack = vec![(0usize, 0usize)];
        while let Some((node, outer)) = stack.pop() {
            let depth = outer + usize::from(self.nodes[node].tag == Tag::Li);
            if let Some(id) = self.nodes[node].text {
                paras.insert(id, depth);
            }
            for &child in &self.nodes[node].children {
                if self.nodes[child].tag == Tag::Pre {
                    codes.insert(child, depth);
                } else {
                    stack.push((child, depth));
                }
                if let Some(id) = self.nodes[child].tail {
                    paras.insert(id, depth);
                }
            }
        }
        (paras, codes)
    }
}

#[derive(Clone, Copy)]
enum Track<'a> {
    Lists,
    Directives,
    Bodies,
    /// With the number of the HTML element that holds each line.
    BlockMarkers(&'a [usize]),
}

fn parse_source<'s>(source: &'s Source<'s>, track: Track<'s>) -> Option<Parser<'s>> {
    let containers = !matches!(track, Track::Lists);
    let prepared = preprocess(source, containers);
    let lines: Vec<_> = prepared.iter().map(|(idx, text)| Ln { idx: *idx, text }).collect();
    // Every nesting level re-measures the indentation of the lines below it, so
    // the work grows with the square of the indentation; a document past the
    // limit is left unmodeled instead of parsed.
    let work: usize = lines
        .iter()
        .map(|l| {
            let indent = leading_spaces(l.text);
            indent * indent / 4
        })
        .sum();
    if work > MAX_INDENT_WORK {
        return None;
    }
    let mut parser = Parser::new(source.lines.len());
    if containers {
        parser.directive_lines = Some(vec![false; source.lines.len()]);
    }
    if matches!(track, Track::Bodies | Track::BlockMarkers(_)) {
        parser.bodies = Some(vec![BodyLine::Other; source.lines.len()]);
    }
    if let Track::BlockMarkers(elements) = track {
        parser.block_markers = Some(BlockMarkers::new(source, elements));
    }
    let blocks = split_blocks(&lines);
    parser.parse_blocks(0, blocks);
    (!parser.overrun).then_some(parser)
}

/// Per source line, what the parser produced.
fn line_model(source: &Source<'_>) -> Option<LineModel> {
    let parser = parse_source(source, Track::Lists)?;
    let (paras, codes) = parser.leaf_depths();
    let item_depth = parser
        .kinds
        .iter()
        .map(|leaves| {
            leaves.iter().rev().find_map(|leaf| match leaf {
                Leaf::Marker => None,
                Leaf::Para(id) | Leaf::Heading(id) => paras.get(id).copied(),
                Leaf::Code(id) => codes.get(id).copied(),
            })
        })
        .collect();
    Some(LineModel {
        kinds: parser.kinds,
        code_text: parser.code_text,
        item_depth,
        line_list: parser.line_list,
    })
}

/// Container-relative lines for Markdown block processors.
#[derive(Clone, Copy)]
pub(crate) enum BodyLine {
    /// The suffix of the expanded line that remains after the container
    /// margins. A definition may span several lines of one paragraph.
    Paragraph {
        first: usize,
        len: usize,
    },
    Code,
    Other,
}

pub(crate) fn body_lines(source: &Source<'_>) -> Option<Vec<BodyLine>> {
    parse_source(source, Track::Bodies)?.bodies
}

/// What the lines of a document are to PyMdown blocks.
pub(crate) struct BlockMarkerLines {
    /// Whether each line is a block marker at the margin of its container.
    pub markers: Vec<bool>,
    /// Whether the lines from here on are in a block, on each line where that can
    /// change. Blocks in a quote are left out.
    pub inside: Vec<Option<bool>>,
    /// Whether the block around the lines above each line ends with its container.
    pub ends_above: Vec<bool>,
    /// Whether each line is the text of an indented code sample.
    pub code: Vec<bool>,
}

/// `elements` has the number of the HTML element around each line, and is empty in a
/// document without block HTML. `None` when the document is too deeply nested to model.
pub(crate) fn block_marker_lines<'a>(source: &'a Source<'a>, elements: &'a [usize]) -> Option<BlockMarkerLines> {
    let parser = parse_source(source, Track::BlockMarkers(elements))?;
    let markers = parser.block_markers?;
    Some(BlockMarkerLines {
        markers: markers.lines,
        inside: markers.inside,
        ends_above: markers.ends_above,
        code: parser
            .bodies?
            .iter()
            .map(|line| matches!(line, BodyLine::Code))
            .collect(),
    })
}

/// PyMdown block, admonition and tab openers after container margins are removed.
pub(crate) fn directive_lines(source: &Source<'_>) -> Option<Vec<bool>> {
    parse_source(source, Track::Directives)?.directive_lines
}

/// Whether the parser reads each line as the start of a list item. `None`
/// when the document is too deeply nested to model.
pub(crate) fn marker_lines(source: &Source<'_>) -> Option<Vec<bool>> {
    Some(
        line_model(source)?
            .kinds
            .iter()
            .map(|leaves| leaves.contains(&Leaf::Marker))
            .collect(),
    )
}

/// Region of each line: a run of blocks that starts at a root-level block that
/// is neither indented nor a list. Lines in different regions cannot influence
/// each other.
fn regions(source: &Source<'_>) -> Vec<usize> {
    let prepared = preprocess(source, false);
    let lines: Vec<_> = prepared.iter().map(|(idx, text)| Ln { idx: *idx, text }).collect();
    let mut region_of = vec![0; source.lines.len()];
    let mut starts: Vec<usize> = Vec::new();
    for block in split_blocks(&lines) {
        let Some(first) = block.first() else { continue };
        let boundary =
            !first.text.is_empty() && !first.text.starts_with("    ") && !olist_test(block) && !ulist_test(block);
        if boundary {
            starts.push(first.idx);
        }
    }
    let mut region = 0;
    let mut next = 0;
    for (idx, slot) in region_of.iter_mut().enumerate() {
        while next < starts.len() && starts[next] <= idx {
            next += 1;
            region += 1;
        }
        *slot = region;
    }
    region_of
}

/// Renumber the lists of `line_list` by first appearance in each region, so two
/// parses compare which items share a list and what kind of list it is.
fn canonical_lists(line_list: &[Option<(usize, bool)>], region_of: &[usize]) -> Vec<Option<(usize, bool)>> {
    let mut maps: HashMap<(usize, usize), usize> = HashMap::new();
    let mut counters: HashMap<usize, usize> = HashMap::new();
    line_list
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            entry.map(|(list, ordered)| {
                let region = region_of[idx];
                let counter = counters.entry(region).or_insert(0);
                let n = *maps.entry((region, list)).or_insert_with(|| {
                    *counter += 1;
                    *counter
                });
                (n, ordered)
            })
        })
        .collect()
}

/// Renumber leaf ids by first appearance so two parses compare structurally.
fn canonical(kinds: &[Vec<Leaf>], region_of: &[usize]) -> Vec<Vec<Leaf>> {
    let mut maps: HashMap<(usize, u8, usize), usize> = HashMap::new();
    let mut counters: HashMap<usize, usize> = HashMap::new();
    kinds
        .iter()
        .enumerate()
        .map(|(idx, leaves)| {
            let region = region_of[idx];
            leaves
                .iter()
                .map(|leaf| match *leaf {
                    Leaf::Marker => Leaf::Marker,
                    Leaf::Para(id) | Leaf::Code(id) | Leaf::Heading(id) => {
                        let kind = match leaf {
                            Leaf::Para(_) => 0,
                            Leaf::Code(_) => 1,
                            _ => 2,
                        };
                        let counter = counters.entry(region).or_insert(0);
                        let n = *maps.entry((region, kind, id)).or_insert_with(|| {
                            *counter += 1;
                            *counter
                        });
                        match kind {
                            0 => Leaf::Para(n),
                            1 => Leaf::Code(n),
                            _ => Leaf::Heading(n),
                        }
                    }
                })
                .collect()
        })
        .collect()
}

/// Regions whose lines are read differently in `after` than in `before`: a
/// line changed kind (paragraph, code, item marker), paragraphs and code
/// blocks were merged or split, or a line joined or left a list. `None` when the model cannot decide (the line
/// counts differ or the document is too deeply nested to model).
pub(crate) fn differing_regions(
    before: &Source<'_>,
    after: &Source<'_>,
    owner_of_line: &HashMap<usize, usize>,
) -> Option<BTreeSet<usize>> {
    if before.lines.len() != after.lines.len() {
        return None;
    }
    let region_of = regions(before);
    let (old, new) = (line_model(before)?, line_model(after)?);
    let a = canonical(&old.kinds, &region_of);
    let b = canonical(&new.kinds, &region_of);
    // The line of the item marker that opens `depth` for the line at `at`. Only
    // lines that start items are candidates, and the answer for a run of lines
    // between two candidates is the same, so it is computed once per run.
    let markers: Vec<(usize, usize)> = (0..new.kinds.len())
        .filter_map(|j| {
            let count = new.kinds[j].iter().filter(|k| **k == Leaf::Marker).count();
            (count > 0 && new.item_depth[j].is_some()).then_some((j, count))
        })
        .collect();
    let mut opening_cache: HashMap<(usize, usize), Option<usize>> = HashMap::new();
    let mut opening_marker = |at: usize, depth: usize| {
        let before = markers.partition_point(|&(j, _)| j < at);
        *opening_cache.entry((before, depth)).or_insert_with(|| {
            markers[..before]
                .iter()
                .rev()
                .find(|&&(j, count)| new.item_depth[j].is_some_and(|d| d >= depth && d + 1 - count <= depth))
                .map(|&(j, _)| j)
        })
    };
    // A line may move deeper inside the list it is already in (a paragraph
    // re-parented under the nested item). A line from outside every list may
    // join one only into the item the fix meant it for, and only when
    // Python-Markdown reads that item's marker as one. No line may leave a
    // list or move to a shallower one.
    let mut moved_across_a_list = |i: usize| match (old.item_depth[i], new.item_depth[i]) {
        (Some(0), Some(to)) if to > 0 => owner_of_line
            .get(&i)
            .is_none_or(|&owner| opening_marker(i, to) != Some(owner)),
        (Some(from), Some(to)) => to < from,
        _ => false,
    };
    let lists_before = canonical_lists(&old.line_list, &region_of);
    let lists_after = canonical_lists(&new.line_list, &region_of);
    let mut differing: BTreeSet<usize> = (0..a.len())
        .filter(|&i| {
            a[i] != b[i]
                || old.code_text[i] != new.code_text[i]
                || lists_before[i] != lists_after[i]
                || moved_across_a_list(i)
        })
        .map(|i| region_of[i])
        .collect();
    differing.extend(unmodeled_regions(before, &region_of));
    Some(differing)
}

/// Whether a line starts a construct the model does not parse (quotes,
/// admonitions, definition lists, tables), so the model cannot tell how it
/// reads around a moved line.
fn is_unmodeled(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with('>')
        || t.starts_with("*[")
        || t.starts_with("!!!")
        || t.starts_with("???")
        || t.starts_with(": ")
        || t.contains('|')
        || is_reference_definition(t)
        || is_thematic_break(t)
        || is_setext_underline(t)
        || t.starts_with('<')
}

/// `[id]: url`, which Python-Markdown removes from the text once the line
/// starts a paragraph.
fn is_reference_definition(trimmed: &str) -> bool {
    trimmed.starts_with('[') && trimmed.contains("]:")
}

/// Three or more of one of `-`, `*` or `_`, with spaces between them.
fn is_thematic_break(trimmed: &str) -> bool {
    let Some(mark @ ('-' | '*' | '_')) = trimmed.chars().next() else {
        return false;
    };
    trimmed.chars().all(|c| c == mark || c == ' ') && trimmed.chars().filter(|&c| c == mark).count() >= 3
}

/// Whether a line inside a fenced block starts at the column of the opener.
/// Python-Markdown keeps the leading spaces of an indented fence's lines in
/// the paragraph it reads them as, so a fix that re-indents the block must
/// move every line together; the model cannot verify that.
fn flush_with_opener(source: &Source<'_>, idx: usize) -> bool {
    let opener = source.fence_openers.range(..idx).next_back();
    opener.is_none_or(|&o| {
        leading_spaces(&expand_tabs(source.lines[idx])) == leading_spaces(&expand_tabs(source.lines[o]))
    })
}

/// A run of `=`, or of two or more `-`, which turns the paragraph above it
/// into a heading.
fn is_setext_underline(trimmed: &str) -> bool {
    let t = trimmed.trim_end();
    (!t.is_empty() && t.chars().all(|c| c == '=')) || (t.len() >= 2 && t.chars().all(|c| c == '-'))
}

/// A line inside a fenced block that Python-Markdown would parse as structure
/// if it did not recognise the fence: a blank line, a list marker, a heading
/// or a quote.
fn is_structural_inside_fence(line: &str) -> bool {
    let t = line.trim_start();
    is_unmodeled(line)
        || t.is_empty()
        || t.starts_with('#')
        || t.starts_with('>')
        || t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("+ ")
        || t.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// A single `-` directly under a text line: Python-Markdown reads it as the
/// underline of a level-two heading (below a blank line it is a bare list marker).
fn is_lone_hyphen_under_text(line: &str, above: &str) -> bool {
    line.trim() == "-" && !above.trim().is_empty()
}

/// Whether a line holds whitespace other than spaces, tabs and a carriage
/// return. Python-Markdown and the line model disagree on whether such a line is
/// blank, so a block made of it may exist for one and not the other.
fn has_exotic_space(line: &str) -> bool {
    line.chars()
        .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\r'))
}

/// Whether a tab follows the line's text. Python-Markdown expands tabs to the
/// next multiple of four columns, so re-indenting the line moves where the tab
/// ends and changes the spaces it stands for.
fn has_inner_tab(line: &str) -> bool {
    line.trim_start().contains('\t')
}

/// Whether a line holds a backtick run that no run of the same length on the
/// line closes, or runs of different lengths (one can sit inside the other's
/// span, so pairing by length cannot tell what closes): a code span that continues across lines keeps its inner
/// indentation verbatim, so re-indenting only some of its lines changes its text.
fn has_unpaired_backticks(line: &str) -> bool {
    let mut runs: HashMap<usize, usize> = HashMap::new();
    let mut length = 0;
    for c in line.chars().chain(std::iter::once(' ')) {
        if c == '`' {
            length += 1;
        } else if length > 0 {
            *runs.entry(length).or_default() += 1;
            length = 0;
        }
    }
    runs.len() > 1 || runs.values().any(|count| count % 2 == 1)
}

/// Regions that hold an unmodeled construct below their first line. A region
/// that is itself a quote is left to the per-line model, which reads quoted
/// text as the paragraphs they are.
fn unmodeled_regions(source: &Source<'_>, region_of: &[usize]) -> BTreeSet<usize> {
    let mut first: HashMap<usize, usize> = HashMap::new();
    for (idx, &region) in region_of.iter().enumerate() {
        first.entry(region).or_insert(idx);
    }
    // A region holds a list when any of its lines reads as an item marker.
    let mut has_list: HashSet<usize> = HashSet::new();
    for (idx, &region) in region_of.iter().enumerate() {
        if child_match(source.lines[idx].trim_start()).is_some() {
            has_list.insert(region);
        }
    }
    let quoted_start = |region: usize| {
        !has_list.contains(&region)
            && first
                .get(&region)
                .is_some_and(|&i| source.lines[i].trim_start().starts_with('>'))
    };
    (0..source.lines.len())
        .filter(|&idx| {
            if has_exotic_space(source.lines[idx]) {
                true
            } else if source.fence_inside.contains(&idx) {
                is_structural_inside_fence(source.lines[idx])
                    || !flush_with_opener(source, idx)
                    || has_inner_tab(source.lines[idx])
            } else if source.fence_openers.contains(&idx) {
                false
            } else {
                (is_unmodeled(source.lines[idx]) && !quoted_start(region_of[idx]))
                    || has_unpaired_backticks(source.lines[idx])
                    || has_inner_tab(source.lines[idx])
                    || (idx > 0 && is_lone_hyphen_under_text(source.lines[idx], source.lines[idx - 1]))
            }
        })
        .map(|idx| region_of[idx])
        .collect()
}

/// The region of each line of `source`.
pub(crate) fn line_regions(source: &Source<'_>) -> Vec<usize> {
    regions(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(text: &str) -> Vec<Vec<Leaf>> {
        let lines: Vec<&str> = text.split('\n').collect();
        let none = BTreeSet::new();
        let source = Source {
            lines: &lines,
            fence_openers: &none,
            fence_inside: &none,
        };
        canonical(&line_model(&source).unwrap().kinds, &vec![0; lines.len()])
    }

    fn kinds(text: &str) -> String {
        leaves(text)
            .iter()
            .map(|l| {
                l.iter()
                    .map(|k| match k {
                        Leaf::Marker => 'M',
                        Leaf::Para(_) => 'P',
                        Leaf::Code(_) => 'C',
                        Leaf::Heading(_) => 'H',
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    #[test]
    fn a_heading_ends_the_paragraph_before_a_list() {
        assert_eq!(kinds("# Heading\n- a\n\n  text"), "H,MP,,P");
        assert_eq!(kinds("para\n# Heading\n- a"), "P,H,MP");
    }

    #[test]
    fn a_document_indented_too_deeply_to_model_in_bounded_time_is_not_modeled() {
        let text: String = (0..1200).map(|i| "    ".repeat(i) + "- x\n").collect();
        let lines: Vec<&str> = text.split('\n').collect();
        let none = BTreeSet::new();
        let source = Source {
            lines: &lines,
            fence_openers: &none,
            fence_inside: &none,
        };
        assert!(marker_lines(&source).is_none());
    }

    #[test]
    fn nested_item_continuation_is_a_paragraph() {
        assert_eq!(kinds("- a\n  - b\n\n    c"), "MP,MP,,P");
        assert_eq!(kinds("- a\n  - b\n\n        c"), "MP,MP,,C");
    }

    #[test]
    fn chained_item_with_a_text_marker_between_reads_text_as_code() {
        // `1)` is not a marker, so the four-column line after it is still the
        // outer item's text at one level, and the inner item's code at two.
        assert_eq!(kinds("- - a\n\n    1) b\n\n    text"), "MMP,,P,,P");
    }

    #[test]
    fn a_marker_indented_past_eight_columns_is_paragraph_text() {
        // Python-Markdown matches continuation items at four to seven columns
        // only; further in, the marker is plain text of the paragraph above.
        assert_eq!(kinds("- a\n      - b"), "MP,MP");
        assert_eq!(kinds("- a\n         - b"), "MP,P");
        assert_eq!(kinds("- b\n          -   c"), "MP,P");
    }

    #[test]
    fn a_paragraph_and_a_code_block_are_numbered_apart() {
        // The last paragraph is the fourth leaf: it never takes the number the
        // code block before it was given.
        let numbered = leaves(" - a\n\n        * a\n   10. word two\n      - - text\n");
        assert_eq!(
            numbered,
            vec![
                vec![Leaf::Marker, Leaf::Para(1)],
                vec![],
                vec![Leaf::Code(2)],
                vec![Leaf::Marker, Leaf::Para(3)],
                vec![Leaf::Marker, Leaf::Marker, Leaf::Para(4)],
                vec![],
            ]
        );
    }

    #[test]
    fn code_without_an_open_item() {
        assert_eq!(kinds("text\n\n    code"), "P,,C");
    }

    #[test]
    fn moving_a_paragraph_between_owners_keeps_its_kind() {
        assert_eq!(kinds("- a\n  - b\n\n  c"), kinds("- a\n  - b\n\n    c"));
    }

    #[test]
    fn turning_prose_into_code_is_a_difference() {
        let before: Vec<&str> = "- - a\n\n    1) b\n\n    text".split('\n').collect();
        let after: Vec<&str> = "- - a\n\n    1) b\n\n        text".split('\n').collect();
        let none = BTreeSet::new();
        let b = Source {
            lines: &before,
            fence_openers: &none,
            fence_inside: &none,
        };
        let a = Source {
            lines: &after,
            fence_openers: &none,
            fence_inside: &none,
        };
        assert_eq!(differing_regions(&b, &a, &HashMap::new()), Some(BTreeSet::from([0])));
    }

    fn differing(before: &str, after: &str) -> Option<BTreeSet<usize>> {
        differing_owned(before, after, &HashMap::new())
    }

    fn differing_owned(before: &str, after: &str, owners: &HashMap<usize, usize>) -> Option<BTreeSet<usize>> {
        let before: Vec<&str> = before.split('\n').collect();
        let after: Vec<&str> = after.split('\n').collect();
        let none = BTreeSet::new();
        let b = Source {
            lines: &before,
            fence_openers: &none,
            fence_inside: &none,
        };
        let a = Source {
            lines: &after,
            fence_openers: &none,
            fence_inside: &none,
        };
        differing_regions(&b, &a, owners)
    }

    #[test]
    fn a_paragraph_joining_a_list_is_accepted_only_under_its_owning_item() {
        let (before, after) = ("- a\n\n  text", "- a\n\n    text");
        // The owner is the item on line 0, which is the item the line joins.
        assert_eq!(
            differing_owned(before, after, &HashMap::from([(2, 0)])),
            Some(BTreeSet::new())
        );
        // An owner that is not the item the line joins (here: not a marker the
        // model reads) is a difference.
        assert_eq!(
            differing_owned(before, after, &HashMap::from([(2, 1)])).map(|r| r.len()),
            Some(1)
        );
        // Round 8: the owner `1) b` is text for Python-Markdown, not an item.
        assert_eq!(
            differing_owned(
                "- - a\n\n    1) b\n\n    text",
                "- - a\n\n    1) b\n\n        text",
                &HashMap::from([(4, 2)])
            )
            .map(|r| r.len()),
            Some(1)
        );
    }

    #[test]
    fn a_paragraph_joining_a_list_from_outside_it_is_a_difference() {
        // Two columns: a paragraph after the list. Four: inside the item.
        assert_eq!(
            differing("- a\n\n  text", "- a\n\n    text").map(|regions| regions.len()),
            Some(1)
        );
    }

    #[test]
    fn a_paragraph_moving_deeper_inside_its_list_is_not_a_difference() {
        // Six columns under `- b` at four: still the outer item's paragraph.
        // Eight: the nested item's.
        assert_eq!(
            differing("- a\n    - b\n\n      text", "- a\n    - b\n\n        text"),
            Some(BTreeSet::new())
        );
    }

    /// In a later paragraph than the one that opened the inner block, the outer
    /// closing marker is text of the list item, which goes on below it. Raw HTML
    /// ends a paragraph like a blank line does.
    #[test]
    fn an_outer_block_marker_in_a_later_paragraph_is_text() {
        for between in ["", HTML_PLACEHOLDER] {
            let text = format!(
                "//// details\n/// details\n{between}\n- a\n////\n\n    ///// html | pre\n    b\n    /////\n\n///\n\n////"
            );
            let lines: Vec<&str> = text.split('\n').collect();
            let none = BTreeSet::new();
            let source = Source {
                lines: &lines,
                fence_openers: &none,
                fence_inside: &none,
            };
            let markers = block_marker_lines(&source, &[]).unwrap().markers;
            let found: Vec<usize> = (0..lines.len()).filter(|&idx| markers[idx]).collect();
            assert_eq!(found, [0, 1, 6, 8, 10, 12], "{between:?}");
        }
    }
}
