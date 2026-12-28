/*! CodeMirror 6 and its runtime dependencies are MIT licensed.
 *  See /javascripts/playground-editor.licenses.txt for notices. */

import { closeBrackets, closeBracketsKeymap } from '@codemirror/autocomplete';
import {
  defaultKeymap,
  history,
  historyKeymap,
  invertedEffects,
  isolateHistory,
  undo,
  undoDepth,
} from '@codemirror/commands';
import {
  HighlightStyle,
  bracketMatching,
  syntaxHighlighting,
} from '@codemirror/language';
import { markdownLanguage } from '@codemirror/lang-markdown';
import { lintGutter, lintKeymap, setDiagnostics } from '@codemirror/lint';
import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
import {
  Annotation,
  EditorState,
  StateEffect,
  StateField,
  Transaction,
} from '@codemirror/state';
import {
  EditorView,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  placeholder,
  rectangularSelection,
  scrollPastEnd,
} from '@codemirror/view';
import { tags } from '@lezer/highlight';
// The engine is this checkout's own wasm package (`make build-wasm` writes it
// to pkg/), so the playground always runs the rumdl its docs describe.
import initRumdlWasm, { Linter, get_version as getRumdlVersion } from '../../../pkg/rumdl_lib.js';

const externalUpdate = Annotation.define();
const setDocumentMetadata = StateEffect.define();
let wasmReady;

export async function loadRumdl() {
  // A failed load must not stay cached, or a retry would replay the rejection.
  wasmReady ||= initRumdlWasm().catch((error) => {
    wasmReady = undefined;
    throw error;
  });
  await wasmReady;
  return { Linter, get_version: getRumdlVersion };
}

const rumdlHighlightStyle = HighlightStyle.define([
  { tag: tags.heading, color: 'var(--rm-accent)', fontWeight: '700' },
  { tag: [tags.link, tags.url], color: 'var(--rm-success)', textDecoration: 'underline' },
  { tag: tags.strong, color: 'var(--rm-ink)', fontWeight: '700' },
  { tag: tags.emphasis, color: 'var(--rm-ink)', fontStyle: 'italic' },
  { tag: [tags.monospace, tags.contentSeparator], color: 'var(--rm-warning)' },
  { tag: [tags.meta, tags.processingInstruction], color: 'var(--rm-muted)' },
  { tag: tags.comment, color: 'var(--rm-muted)', fontStyle: 'italic' },
]);

function clamp(value, minimum, maximum) {
  return Math.min(Math.max(value, minimum), maximum);
}

// rumdl counts code points, CodeMirror counts UTF-16 units. Most lines use
// identical offsets. On a line with surrogate pairs, remember each boundary
// as we reach it so multiple diagnostics share one scan of the line.
function warningRanges(doc) {
  let line;
  let boundaries;

  function offsetAt(lineNumber, columnNumber) {
    const number = clamp(Number(lineNumber) || 1, 1, doc.lines);
    if (line?.number !== number) {
      line = doc.line(number);
      boundaries = /[\uD800-\uDBFF]/.test(line.text) ? [0] : null;
    }
    // Diagnostic columns omit the document BOM. Fix ranges already include it.
    const bom = number === 1 && line.text.startsWith('\uFEFF') ? 1 : 0;
    const index = clamp((Number(columnNumber) || 1) - 1 + bom, bom, line.length);
    if (!boundaries) return line.from + index;
    while (boundaries.length <= index) {
      const offset = boundaries.at(-1);
      if (offset >= line.length) return line.to;
      boundaries.push(offset + (line.text.codePointAt(offset) > 0xffff ? 2 : 1));
    }
    return line.from + boundaries[index];
  }

  return (warning) => {
    const from = offsetAt(warning.line, warning.column);
    const endLine = Number(warning.end_line) || Number(warning.line) || 1;
    const endColumn = Number(warning.end_column) || (Number(warning.column) || 1) + 1;
    let to = offsetAt(endLine, endColumn);
    if (to <= from) {
      const next = doc.sliceString(from, Math.min(doc.length, from + 2));
      to = Math.min(doc.length, from + (next.codePointAt(0) > 0xffff ? 2 : 1));
    }
    return { from, to };
  };
}

function diagnosticForWarning(range, warning, index, documentSnapshot, onFix) {
  const severity = ['error', 'warning', 'info'].includes(warning.severity)
    ? warning.severity
    : 'warning';

  return {
    ...range,
    severity,
    source: warning.rule_name || 'rumdl',
    message: warning.message,
    markClass: warning.fix == null ? 'cm-rumdl-manual' : 'cm-rumdl-fixable',
    actions: warning.fix == null
      ? undefined
      : [{
        name: 'Fix',
        apply() {
          onFix(index, documentSnapshot);
        },
      }],
  };
}

export function createRumdlEditor({
  parent,
  doc = '',
  metadata = {},
  onChange,
  onFix,
  onFixAll,
  onHistoryChange,
  onLineEndingsNormalized,
}) {
  // CodeMirror stores every line break as LF, so CRLF text arriving through
  // paste or drop is converted. Remember that it happened so the page can say so.
  let incomingCarriageReturns = false;
  const noteIncomingText = (text) => {
    incomingCarriageReturns = typeof text === 'string' && text.includes('\r');
    return false;
  };

  const documentMetadata = StateField.define({
    create() {
      return metadata;
    },
    update(value, transaction) {
      for (const effect of transaction.effects) {
        if (effect.is(setDocumentMetadata)) value = effect.value;
      }
      return value;
    },
  });

  const state = EditorState.create({
    doc,
    extensions: [
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      documentMetadata,
      invertedEffects.of((transaction) => {
        const effects = [];
        for (const effect of transaction.effects) {
          if (effect.is(setDocumentMetadata)) {
            effects.push(setDocumentMetadata.of(transaction.startState.field(documentMetadata)));
          }
        }
        return effects;
      }),
      drawSelection(),
      dropCursor(),
      EditorState.allowMultipleSelections.of(true),
      EditorState.tabSize.of(2),
      bracketMatching(),
      closeBrackets(),
      rectangularSelection(),
      crosshairCursor(),
      highlightActiveLine(),
      highlightSelectionMatches(),
      EditorView.lineWrapping,
      scrollPastEnd(),
      placeholder('Type or paste Markdown here…'),
      markdownLanguage,
      syntaxHighlighting(rumdlHighlightStyle),
      lintGutter({ hoverTime: 180 }),
      keymap.of([
        {
          key: 'Mod-Enter',
          preventDefault: true,
          run() {
            onFixAll();
            return true;
          },
        },
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...searchKeymap,
        ...historyKeymap,
        ...lintKeymap,
      ]),
      EditorView.contentAttributes.of({
        'aria-label': 'Markdown editor',
        'aria-describedby': 'pg-editor-help',
        autocapitalize: 'off',
        autocomplete: 'off',
        spellcheck: 'false',
      }),
      EditorView.domEventHandlers({
        paste: (event) => noteIncomingText(event.clipboardData?.getData('text/plain')),
        drop: (event) => noteIncomingText(event.dataTransfer?.getData('text/plain')),
      }),
      EditorView.updateListener.of((update) => {
        onHistoryChange?.({
          canUndo: undoDepth(update.state) > 0,
          metadata: update.state.field(documentMetadata),
        });
        if (update.docChanged) {
          const isExternal = update.transactions.some((transaction) => transaction.annotation(externalUpdate));
          if (!isExternal) {
            onChange(update.state.doc.toString(), update.state.field(documentMetadata));
          }
          const receivedText = update.transactions.some((transaction) => (
            transaction.isUserEvent('input.paste') || transaction.isUserEvent('input.drop')
          ));
          if (receivedText && incomingCarriageReturns) onLineEndingsNormalized?.();
          if (receivedText) incomingCarriageReturns = false;
        }
      }),
    ],
  });

  const view = new EditorView({ state, parent });

  return {
    focus() {
      view.focus();
    },

    getValue() {
      return view.state.doc.toString();
    },

    setValue(value, options = {}) {
      const nextValue = String(value);
      const currentValue = view.state.doc.toString();
      const nextMetadata = options.metadata ?? view.state.field(documentMetadata);
      const metadataChanged = nextMetadata !== view.state.field(documentMetadata);
      if (nextValue === currentValue && !metadataChanged) return;

      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: nextValue },
        effects: setDocumentMetadata.of(nextMetadata),
        annotations: [
          externalUpdate.of(true),
          Transaction.addToHistory.of(options.addToHistory !== false),
          isolateHistory.of('full'),
        ],
      });
    },

    setMetadata(nextMetadata) {
      view.dispatch({
        effects: setDocumentMetadata.of(nextMetadata),
        annotations: Transaction.addToHistory.of(false),
      });
    },

    canUndo() {
      return undoDepth(view.state) > 0;
    },

    undo() {
      return undo(view);
    },

    resetScroll() {
      view.scrollDOM.scrollTop = 0;
      view.scrollDOM.scrollLeft = 0;
    },

    setWarnings(warnings, documentSnapshot = view.state.doc.toString()) {
      const rangeFor = warningRanges(view.state.doc);
      const diagnostics = warnings.map((warning, index) => (
        diagnosticForWarning(rangeFor(warning), warning, index, documentSnapshot, onFix)
      ));
      view.dispatch(setDiagnostics(view.state, diagnostics));
    },

    revealWarning(warning) {
      const range = warningRanges(view.state.doc)(warning);
      view.dispatch({
        selection: { anchor: range.from, head: range.to },
        effects: EditorView.scrollIntoView(range.from, { y: 'center' }),
      });
      view.focus();
    },

    destroy() {
      view.destroy();
    },
  };
}
