# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.5.0](https://github.com/rvben/rumdl/compare/v0.4.5...v0.5.0) - 2026-12-31

### Breaking Changes

- **code-block-tools**: require permission to run external commands ([3ed4fa4](https://github.com/rvben/rumdl/commit/3ed4fa4773fb27a72c110acdfee2b7402d6cc924))

### Migrating external code-block tools

Project settings can select external commands. Starting with this release,
you must also give rumdl permission to run them, including version checks.

- **CLI and CI.** For trusted projects, review the commands and add
  `--allow-code-block-tools` to `rumdl check` or `rumdl fmt`. To check or
  format only the outer Markdown, use `--no-code-block-tools`. Without
  permission, a file batch that requests external commands exits with
  code 2 before writing any file. Keep the permission flag out of jobs
  that process untrusted contributions.
- **Watch mode.** Review new files and changed tool settings, then restart
  the watcher to approve them.
- **Editors.** Markdown diagnostics continue without approval. Pass
  `--allow-code-block-tools <ROOT>` to `rumdl server` for each trusted
  folder, using an absolute path. Restart after reviewing changed tool
  settings. A nested folder with different settings needs its own approval.
- **Rust library.** Use `RunState::with_external_tools()` to authorize an
  invocation. Direct executor users pass the state to
  `ToolExecutor::with_run_state`.

External commands run with your permissions. Approval does not sandbox them.

### Added

- **MD073**: require a TOC in files longer than N lines (#1171) ([6ce53e6](https://github.com/rvben/rumdl/commit/6ce53e69cddf8b6234592df88a2871d4b0a16026))

### Fixed

- **MD049,MD050**: offer no fix when the new markers would pair up inside the text (#1180) ([03b737f](https://github.com/rvben/rumdl/commit/03b737f0e7e29f695de56a72ea823b5f2e2abc88))
- **discovery**: omit explicitly refused files from wildcard warnings ([e40eee4](https://github.com/rvben/rumdl/commit/e40eee4e9bd1ec41e2e59aad570f095a7418c242))
- **ci**: keep the fuzz lockfile to the dependency cooldown ([2160949](https://github.com/rvben/rumdl/commit/216094981fb643c6ec14e035733c6b620b72d2b1))
- **MD009**: accept hard_break_style in direct rule configuration (#1174) ([53e1235](https://github.com/rvben/rumdl/commit/53e1235945027d7beac1fa14617c3becf08a509b))
- **MD012**: detect trailing blank lines in CRLF documents (#1176) ([0169404](https://github.com/rvben/rumdl/commit/016940468a20317d466c89b8700ae15a25f3695e))
- **MD073**: preserve manual contents lists and generate valid links ([9dd689e](https://github.com/rvben/rumdl/commit/9dd689e8a0051831fe6528b442931b35ff83e8bd))
- **MD063**: distinguish heading attributes from visible text ([6ab2e8e](https://github.com/rvben/rumdl/commit/6ab2e8e255ef72b6adc04b22d75471dafb0a6990))
- **ci**: hold back Oxc updates that need a newer Rust than the MSRV ([84bd4ab](https://github.com/rvben/rumdl/commit/84bd4abf90d936440583a8319cd46ba102328ad2))
- **ci**: read flavor names from the current SchemaStore schema shape ([862f047](https://github.com/rvben/rumdl/commit/862f047e357e15ce0127c9f00d03ac9887edf2d1))
- **MD063**: preserve spaced heading attribute lists (#1161) ([28d7c9f](https://github.com/rvben/rumdl/commit/28d7c9fb941cac442a0e719101e0ed9862d98252))

### Performance

- **discovery**: avoid reclassifying walked files ([991229c](https://github.com/rvben/rumdl/commit/991229c97b933018e877d2caf610740269265d91))
- reuse list and emphasis events for braces outside headings ([2e91f03](https://github.com/rvben/rumdl/commit/2e91f035d632dcb1d728aefdbe831be13d0a0713))
- **MD054**: skip link fix planning when all styles are allowed ([e54c846](https://github.com/rvben/rumdl/commit/e54c8466b9755801badbb52ee3c5700528aadbea))

## [0.4.5](https://github.com/rvben/rumdl/compare/v0.4.4...v0.4.5) - 2026-12-29

### Added

- **cli**: add --extend-exclude to check and fmt ([17f59d7](https://github.com/rvben/rumdl/commit/17f59d7ccacfc8168043d73c0e03f30ec0cfacd3))
- **MD009**: support consistent hard breaks in Standard Markdown (#1102) ([b990ef0](https://github.com/rvben/rumdl/commit/b990ef068d6e78e6e77faa50a8d19eae4eb005eb))
- speed up Markdown checks and improve playground editing ([753ffd0](https://github.com/rvben/rumdl/commit/753ffd0f1257088d31afd488761151fbaee590f5))
- **wasm**: accept the dollar-math setting ([7fed318](https://github.com/rvben/rumdl/commit/7fed318c2a637f0d441b97e5f04dc5f5c652f560))

### Fixed

- **MD048**: preserve literal code and info strings in list fences ([083d791](https://github.com/rvben/rumdl/commit/083d791bfb1c3b230e0348ee03d9208efbfd838c))
- **MD048**: recognize an opening fence after a list marker (#1157) ([5ad6009](https://github.com/rvben/rumdl/commit/5ad6009c343be807f233483a336277dc67d6de34))
- **cli**: validate quoted inline directives after a byte order mark ([ae27e69](https://github.com/rvben/rumdl/commit/ae27e6911500f6d114e4f32c399fab890579488d))
- **MD077**: preserve fence-like text inside code blocks (#1169) ([3eb3b47](https://github.com/rvben/rumdl/commit/3eb3b4792f1c0498148237978025b34753ca9768))
- **MD032**: leave numbered text alone when it is indented like code (#1163) ([7ab2488](https://github.com/rvben/rumdl/commit/7ab24883a1c9685c43263ad250cc4dee0e36f7f6))
- **MD040**: report unusable preferred alias keys and conflicting spellings (#1162) ([fa92623](https://github.com/rvben/rumdl/commit/fa92623aba7fe04e52b0c9d5bdc2008d6af7b6d4))
- **MD027**: accept text below a fence that starts a list item ([8d79296](https://github.com/rvben/rumdl/commit/8d7929679182caf48bc4bf842bb2fa9c19f937f2))
- **lsp**: read the options of a rule as a config file has them ([e9fae3b](https://github.com/rvben/rumdl/commit/e9fae3bed664847efa1e88da4307a32270b4fd5a))
- **lsp**: apply server options and rule settings that arrive together ([dfdc296](https://github.com/rvben/rumdl/commit/dfdc296b3def24aacc06d9f82d6158f26d014ec0))
- **lsp**: select rules by the editor's lists as a config file does ([878e8c1](https://github.com/rvben/rumdl/commit/878e8c163f488ccdefb41d79dfc07848d8101bfe))
- **config**: read inline comments in the document's flavor ([02825d4](https://github.com/rvben/rumdl/commit/02825d4e5abf8af363c846807f4e3da06403a28c))
- **parser**: read indented code in a footnote as code ([8a6cc8c](https://github.com/rvben/rumdl/commit/8a6cc8cd78d1c56920a2e88a8936785ab4703487))
- **parser**: tell code from text in MyST directives and nested blocks ([349e741](https://github.com/rvben/rumdl/commit/349e741171d100b3e5d15f794c907da968a19d4f))
- **mkdocs**: tell code from text in nested admonitions and tabs ([157686f](https://github.com/rvben/rumdl/commit/157686fc1b56d15698b41e40c49be93aa0270263))
- **lsp**: report unknown rule names in the editor settings ([3e7eb08](https://github.com/rvben/rumdl/commit/3e7eb08cb42a2ca7be22c18f2a14bd8c8f4c08da))
- **config**: apply severity and enabled from inline comments ([9504493](https://github.com/rvben/rumdl/commit/9504493e1bf02c225ab401097b78076b24444831))
- **import**: write the format that rumdl reads the output file as ([9dfc6fe](https://github.com/rvben/rumdl/commit/9dfc6fee44270f1f4e3eed0b7016db323f41e9ac))
- **MD064**: preserve spaces in HTML blocks after container markers (#1160) ([bb5d9aa](https://github.com/rvben/rumdl/commit/bb5d9aaf9266eddd7b248d8038d2499a7c1552bd))
- **MD064**: preserve list marker spacing after a nested quote (#1159) ([fbca3c2](https://github.com/rvben/rumdl/commit/fbca3c2c5d43a0a07437e72a0f254ac840803dab))
- **lsp**: resolve link labels and destinations from parsed Markdown ([a5ffbf8](https://github.com/rvben/rumdl/commit/a5ffbf8d7d3fe16a2505c16829d4f55b1bb6b12a))
- **html**: detect raw block boundaries and preserve literal text during reflow ([407ba18](https://github.com/rvben/rumdl/commit/407ba1857a5351c30c54dcd46a1c2f1a5b14bde3))
- **config**: reject malformed JSON around comments and trailing commas ([e648248](https://github.com/rvben/rumdl/commit/e6482485f1c89476decba46165c39f825e87cb10))
- **MD072**: preserve YAML values and comments when sorting frontmatter ([e18a8e0](https://github.com/rvben/rumdl/commit/e18a8e0b0c30217a20429e58f4e1ad6c9575902d))
- **MD057**: check local paths containing @ without treating them as remotes ([931eb20](https://github.com/rvben/rumdl/commit/931eb20c022c8eb09349e6c91635e5740e1ed209))
- **MD010**: distinguish quote prefixes from text in footnote labels ([f33d0c9](https://github.com/rvben/rumdl/commit/f33d0c9f5090eca446d2063b334dcd6bcdaf46ec))
- **MD051**: resolve fragment links across Quarto includes (#1151) ([3d48b4b](https://github.com/rvben/rumdl/commit/3d48b4b82b48fc2772d342c3b62be17600c61322))
- **lsp**: exit the stdio server while the client keeps stdin open (#1155) ([246bb5a](https://github.com/rvben/rumdl/commit/246bb5a99fc108506627943010fac2cd4a74d0ff))
- **MD072**: preserve TOML tables and multiline values when sorting frontmatter (#1152) ([2cb8627](https://github.com/rvben/rumdl/commit/2cb8627035b17c795401e8861fbd4c158876d7b2))
- **MD072**: keep column-zero YAML list items with their key (#1154) ([e92e2b0](https://github.com/rvben/rumdl/commit/e92e2b06b1999c0c9f222dee81dd274dd88efaf5))
- **MD057**: check file paths containing @ for missing targets (#1153) ([f71bc2f](https://github.com/rvben/rumdl/commit/f71bc2f6768fefa5115b3b15bb93c60880f245a5))
- **MD010**: count characters when locating indented code after a footnote (#1156) ([03ce027](https://github.com/rvben/rumdl/commit/03ce02772268a2362441cf5172c254401003eb80))
- **MD051**: make MkDocs heading anchors from the rendered text (#1147) ([662679d](https://github.com/rvben/rumdl/commit/662679d62d63afe94e0e52edf294fadbe27c8ab0))
- **rules**: leave inline code after a prose dollar as written (#1148) ([8f7897c](https://github.com/rvben/rumdl/commit/8f7897c2999183fc4eca1143a706a88cd38eacf4))
- **config**: accept trailing commas in markdownlint JSON configs (#1146) ([d9a8574](https://github.com/rvben/rumdl/commit/d9a857468b7e38080db80daa2ee310842d38268e))
- **MD046**: honor closing fences across carriage returns and nested lists ([30ec658](https://github.com/rvben/rumdl/commit/30ec6584443ac8aeb0a135797c25ea75072818aa))
- **config**: apply CLI fixable flags to subdirectory config groups (#1140) ([e634c52](https://github.com/rvben/rumdl/commit/e634c52a51e850714d7f5fc7da3e5dc488b04a16))
- **lsp**: find the target of an inline link from its text (#1149) ([f308352](https://github.com/rvben/rumdl/commit/f308352e3bf799ba08bbf6c640bddabb8c77d4d9))
- **lint_context**: end Type-1 HTML blocks at case-insensitive end tags (#1145) ([2e704c4](https://github.com/rvben/rumdl/commit/2e704c46a7f83b18797fc2a630d073643ddd7975))
- **config**: check an .editorconfig indent with a file's resolved path ([38d8498](https://github.com/rvben/rumdl/commit/38d84988fe7aab99dc535fd01bada90fe471b694))
- **MD013**: wrap emphasis spans containing literal _, ~ or * (#1132) ([0998a71](https://github.com/rvben/rumdl/commit/0998a71f38e8770dab923bcdfb685650b04ea990))
- **config**: read the JSON config that rumdl writes ([3819fb0](https://github.com/rvben/rumdl/commit/3819fb0ab5a9ffeb5f3926e9b68c30d0de3df683))
- **import**: keep rules off and escape text when converting a config ([f8d961f](https://github.com/rvben/rumdl/commit/f8d961f9d68833643225f14a7f6d113f3f0e445b))
- **config**: apply tags in a markdownlint config and report unknown names ([1b5606e](https://github.com/rvben/rumdl/commit/1b5606eddbf43e6cd5ac7a66a4b62a4223f6b95c))
- **config**: report a pattern in a rule option that cannot be used ([76c2cff](https://github.com/rvben/rumdl/commit/76c2cff198d58b09b28cc9f993ec39aa11f6e809))
- **clean**: report config values that cannot be used ([6c8269a](https://github.com/rvben/rumdl/commit/6c8269ab7d32ccca6c37bd629ed16634cc3fd5fb))
- **config**: read rule values in a markdownlint config as markdownlint does ([a2552d2](https://github.com/rvben/rumdl/commit/a2552d2c3d3cb7314ad491038c009580f0ae14c2))
- **config**: count and silence problems inside a rule's section ([b423bdb](https://github.com/rvben/rumdl/commit/b423bdbdcd982d60cfaa451e96238c8a986a22cb))
- **MD013**: apply the length limits and `stern` of a markdownlint config ([0ebcade](https://github.com/rvben/rumdl/commit/0ebcadeadeb6d0f03bb85710f9d9d4bcb067e972))
- **MD013**: keep attribute lists intact when dollar-math is strict ([06c394c](https://github.com/rvben/rumdl/commit/06c394ce016f7d73f8409a825108874d59814ea1))
- **MD021**: format piped closed headings whose custom id contains `{#` ([2afbfcc](https://github.com/rvben/rumdl/commit/2afbfcca472cbe9d17484450444d9d0754016cef))
- **MD064**: leave the spaces after a nested list marker to MD030 ([f0c22e8](https://github.com/rvben/rumdl/commit/f0c22e8c44d4b875e244e7f85955e698366491e8))
- read the body of an HTML block opened on a list item's line as HTML ([569b4fc](https://github.com/rvben/rumdl/commit/569b4fc77bc1331346bd16b061754f8e34385f22))
- **MD018**: leave a paragraph line that starts with a hash as written ([4798d64](https://github.com/rvben/rumdl/commit/4798d641e5dc75ea0d14b6b4c002d988309f07d3))
- **azure_devops**: read only the fences outside a colon fence ([4b383a3](https://github.com/rvben/rumdl/commit/4b383a36a7512c2abf6e5b4f07b629e10a541717))
- **MD023**: flag indented level-1 headings that start with a lowercase letter or digit (#1123) ([7f8fd0e](https://github.com/rvben/rumdl/commit/7f8fd0efdcdd57921b8912e8c8c0903871c0a340))
- **MD021**: check closed ATX headings with a custom id (#1122) ([eb31c73](https://github.com/rvben/rumdl/commit/eb31c73142b62bf7b5d438f0097c4c7e851d86df))
- **MD005**: apply the same fixes on every run ([3fab2ee](https://github.com/rvben/rumdl/commit/3fab2ee317b7c6a344e8c1f890137f8108340ca1))
- **lists**: keep MDX list fixes that are only safe together ([cbc850b](https://github.com/rvben/rumdl/commit/cbc850b2ce10f228b8675c766efbe76be82c8331))
- **MD007**: keep parent items around inline JSX and components in lists ([ef919a7](https://github.com/rvben/rumdl/commit/ef919a7891b3c62128815574471aaa3f813dae66))
- **code-block-tools**: keep tools started together from waiting on each other ([219c10e](https://github.com/rvben/rumdl/commit/219c10e515c27153dbbd8960527b4a27248b63e9))
- **config**: show a warning when an unusable config value is ignored ([53fe68d](https://github.com/rvben/rumdl/commit/53fe68dcc6d3ed080819b3bd27482b448357a470))
- **MD035**: check the configured style before using it ([87d2e56](https://github.com/rvben/rumdl/commit/87d2e56fc6f04c6bbb51f2cf5a4f1c8208a6e450))
- **config**: accept the same flavor names in every flavor setting ([7e3911d](https://github.com/rvben/rumdl/commit/7e3911d9ababf795912a5555d54f0591c68a861c))
- **MD057**: find a file created right after its directory was read ([0ed788c](https://github.com/rvben/rumdl/commit/0ed788ca635b0ef3b584888750284256483de7c4))
- **MD013**: keep content tabs in MkDocs list items as written ([2a9a02e](https://github.com/rvben/rumdl/commit/2a9a02ed91fdaedebdc33c30127c2be6ea347c3c))
- **MD013**: keep PyMdown markers next to prose when reflowing ([f33ecf4](https://github.com/rvben/rumdl/commit/f33ecf48382d8e6ba1aa8c0b3a765534ade83356))
- **MD013**: keep lines holding only `>` when reflowing a list item ([7026602](https://github.com/rvben/rumdl/commit/702660240060f5d9ce843aa7722327f750e8f35a))
- **MD013**: keep PyMdown blocks in list items and footnotes as written ([8364c7a](https://github.com/rvben/rumdl/commit/8364c7a3a8ed566ec4f7d69821474702ccd4d4cf))
- **MD013**: keep later blocks of a MkDocs list item at four columns ([411f41e](https://github.com/rvben/rumdl/commit/411f41e8cf364d0507ab997d330edffb182336fa))
- **mkdocs**: find admonitions next to raw HTML and below front matter ([6c6493f](https://github.com/rvben/rumdl/commit/6c6493fe7605de0e3b0ceea1e5e58b58704e2aa6))
- **mkdocs**: read PyMdown block markers by slash count and outside code ([dcc431c](https://github.com/rvben/rumdl/commit/dcc431caad3a9c41a2813b3623acfc0ff9eb21ad))
- **config**: warn about rule lists that cancel each other out ([3e6e4e7](https://github.com/rvben/rumdl/commit/3e6e4e712baec3bb8138c605f0014c88f5f9405e))
- **schema**: describe the values every rule option accepts ([3741bb5](https://github.com/rvben/rumdl/commit/3741bb5c75b7b8d8b4fd4d5519b0290b226af033))
- **config**: warn about an unknown MD004, MD049 or MD076 style ([723cc46](https://github.com/rvben/rumdl/commit/723cc46aeea534adb63cfc7dd219e6f3680d8c5c))
- **output**: give every GitLab issue its own fingerprint ([ee849b4](https://github.com/rvben/rumdl/commit/ee849b4b86a4560449165dee660030acb7ce4773))
- **MD013**: add [global] dollar-math so currency is not treated as math ([b654069](https://github.com/rvben/rumdl/commit/b6540690b5b915fcc466377434bb383d63d3458e))

### Performance

- **MD034**: skip the masked parse for formatted template links ([a6e06fa](https://github.com/rvben/rumdl/commit/a6e06fa404912c0909046370df655eb351af75ea))
- skip footnote parsing when the shared parser finds no definitions ([8d6c4b9](https://github.com/rvben/rumdl/commit/8d6c4b9a5f56884f18bd67786fca58000c9d1709))
- reuse the inline directive parse during file checks ([8281bd6](https://github.com/rvben/rumdl/commit/8281bd6df1c049fb37aa5098481e3c45a5673ddc))
- skip ordinary prose bytes and unnecessary MD034 template checks ([1c3eed9](https://github.com/rvben/rumdl/commit/1c3eed9d0dc1f44e5a92d9179d38d00836b24e29))
- reuse Hugo tag pairs and reduce repeated Markdown scans ([3714711](https://github.com/rvben/rumdl/commit/3714711bf0a8bd22a21d9957da3250b848f718b4))
- **tests**: run CPU-timed complexity cases in pairs on Linux ([97360c3](https://github.com/rvben/rumdl/commit/97360c36483015e73bfed14784c777a1a7aeec2b))
- **tests**: batch list heading and MDX indentation checks ([b8686cd](https://github.com/rvben/rumdl/commit/b8686cd332ebe756ddc2655617ec8a908f4ea36a))
- **tests**: batch MD013 footnote examples by flavor and mode ([71525a2](https://github.com/rvben/rumdl/commit/71525a21824934989bfeb361202396f89e48751b))
- **tests**: reuse bare-marker files across MD013 fix passes ([6f70a03](https://github.com/rvben/rumdl/commit/6f70a03e6f8e2f46e100154518ea3ef233d27ed3))
- **tests**: batch MD013 link formatting after individual diagnostic checks ([63291e3](https://github.com/rvben/rumdl/commit/63291e38814c329cc45d7ab09dc05a2f0b91b55a))
- **tests**: batch MD013 abbreviation examples by reflow mode ([d19cd5c](https://github.com/rvben/rumdl/commit/d19cd5c5b8e15e18cb16557bcad60cba77d6e520))
- **tests**: batch table fixes by rule and container matrix ([bb020db](https://github.com/rvben/rumdl/commit/bb020db79239297e58befcb99e3957f4bf350f93))
- **tests**: batch MD013 alert and Pandoc reflow cases ([bb71d7e](https://github.com/rvben/rumdl/commit/bb71d7ed515b4e7154a3924594e79b26809f34c6))
- **MD013**: skip sentence and width scans for plain ASCII ([9a8e8f8](https://github.com/rvben/rumdl/commit/9a8e8f8b707235e7c27a0d2e092831f8913bab90))
- **parser**: scan setext attribute boundaries by byte ([ee82a48](https://github.com/rvben/rumdl/commit/ee82a48b7cd54271d6880ad678159cb5ccd9a2ee))
- **tests**: batch tab and whitespace fixes by configuration ([3c3be24](https://github.com/rvben/rumdl/commit/3c3be24ff721287531c29c403e6a74659cad143c))
- **MD013**: skip container and indentation scans without candidates ([1579d20](https://github.com/rvben/rumdl/commit/1579d20905383c98c346d5ff0e638870154e5a70))
- **links**: avoid reparsing comments without link candidates ([dce8851](https://github.com/rvben/rumdl/commit/dce88513ca9472e0c678ecfc5a16722da851fe1a))
- **tests**: prepare MD013 settings once per reflow matrix ([523cbac](https://github.com/rvben/rumdl/commit/523cbac0dc6b5299819f82021f7eb95af6c78488))
- **tests**: reuse cleanup contexts until the next edit ([f38243b](https://github.com/rvben/rumdl/commit/f38243ba0e006ad8b6880cdb52f1e0f14aa76bfd))
- **tests**: share table inputs and render only rewrites ([ccc1069](https://github.com/rvben/rumdl/commit/ccc10697f21d67e3533cd30cdf1ff0a964921c1e))
- **config**: defer rule schemas and suggestions until validation needs them ([2c23276](https://github.com/rvben/rumdl/commit/2c23276647b68b355ec269e28edfb53e46217add))
- **anchors**: scan bounded code spans and restore them in one pass ([10a289c](https://github.com/rvben/rumdl/commit/10a289c93248bb488aadf9b78a03958801762ef6))
- **lint**: skip pattern matching when delimiters are absent ([0070f61](https://github.com/rvben/rumdl/commit/0070f613a08212e0d453b04a612e42d2ff136244))
- **rules**: construct selected rules and reuse them across files ([c67becd](https://github.com/rvben/rumdl/commit/c67becd58964e60778cba63ae4a6a33f84b11b89))
- **fix**: index selected rule dependencies before sorting ([b565501](https://github.com/rvben/rumdl/commit/b565501c40972c0ceaaaa661c4637bf647aa0a94))
- **tests**: group MD013 examples by configuration within each test ([f39b50d](https://github.com/rvben/rumdl/commit/f39b50dc0c7ec299acf78cb29f19d9bd1514f5c0))
- **config**: reuse validation metadata for rule queries and reflow hints ([fb6240b](https://github.com/rvben/rumdl/commit/fb6240b72a081fba59f1cbfc3f778ce4648089ee))
- **config**: derive built-in JSON schemas only for nested table validation ([cd5e697](https://github.com/rvben/rumdl/commit/cd5e697ce573204fca16e5c9ed62ac667eb4a31a))
- **make**: resolve lychee once only when link checks need it ([370b654](https://github.com/rvben/rumdl/commit/370b6540ab1825eb950f800f8ceb69b22f91de81))
- **MD038**: stop rereading a long line for each code span on it ([33ee1d1](https://github.com/rvben/rumdl/commit/33ee1d16a7c044c3e9ff1cf13dd4107bd2298831))
- **mkdocs**: read nested blocks without searching the lines below again ([9145886](https://github.com/rvben/rumdl/commit/9145886f0b38560acc40f86c4a7421f2a7b732f0))

## [0.4.4](https://github.com/rvben/rumdl/compare/v0.4.3...v0.4.4) - 2026-12-23

### Security

- Repository configuration or symlinks could make rumdl delete or overwrite files outside the repository ([GHSA-295v-wm9h-qg3w](https://github.com/rvben/rumdl/security/advisories/GHSA-295v-wm9h-qg3w)). A project's `cache-dir` must now be inside the project. `--cache-dir`, `RUMDL_CACHE_DIR` and user configuration can still name any location. Reported privately by [lawswit](https://github.com/lawswit).

### Added

- **schema**: suggest rule names in the lists that take them ([7ad7a52](https://github.com/rvben/rumdl/commit/7ad7a5262997dc50e5f032b82224f081ab0bb391))
- **MD010**: name the code block language in the message ([2fef430](https://github.com/rvben/rumdl/commit/2fef430603eaba512d8f32ad56be487a547d8061))

### Fixed

- **MD060**: keep the indentation of a table in a list item ([45bdeb9](https://github.com/rvben/rumdl/commit/45bdeb9af4e3dd5f873d50a24ac6bbf708e7f37c))
- **MD054**: keep a link in a heading or table when its title spans lines ([e770955](https://github.com/rvben/rumdl/commit/e770955425393c79e8d3a08b40f2d60fe729a8b0))
- **MD054**: keep a link whose title needs its indentation ([dd9730d](https://github.com/rvben/rumdl/commit/dd9730d6e673549d04297c2d7df1b857e9cba236))
- **config**: honour ALL in per-file-ignores ([e283f6f](https://github.com/rvben/rumdl/commit/e283f6f78e8f5866fc7225c6ecaf00760736da01))
- **ci**: match publish output without a pipe ([8529b88](https://github.com/rvben/rumdl/commit/8529b889d543a2a45dc776c8770f9c42759e0c59))
- read a tab after a closing fence as CommonMark does ([edba060](https://github.com/rvben/rumdl/commit/edba060636921ebc7b306a241548cb852bea15a3))
- **MD013**: add no space between CJK characters when joining short lines ([c4aba16](https://github.com/rvben/rumdl/commit/c4aba16430be5c963089c9f9fa9cb9e51e398dc9))
- **MD013**: keep short parentheticals inside their sentence ([22c701f](https://github.com/rvben/rumdl/commit/22c701f5123a77ab88b3a2a911393a1b358d9368))
- **schema**: correct ranges, defaults and keyword descriptions ([6fb9a14](https://github.com/rvben/rumdl/commit/6fb9a148598ee3ac6e71f4f577e2abe521a5a459))
- **config**: reject an `extends` that is not a string ([ced539d](https://github.com/rvben/rumdl/commit/ced539d141be22ab9151acb773db8d869ffd38b5))
- **MD063**: keep the end of a word that starts in code or a link ([8dcb230](https://github.com/rvben/rumdl/commit/8dcb2302a00476ab3ab203abfa2035f53609def7))
- **MD013**: keep a {{% %}} shortcode whole when splitting sentences ([3c086e9](https://github.com/rvben/rumdl/commit/3c086e99a44e5213e6c2ed9a39932a578267b059))
- **MD063**: keep math and autolinks in a heading as written ([cfd3f32](https://github.com/rvben/rumdl/commit/cfd3f329ea40c486dfa5a4f26c235984a1a4f08d))
- treat the body of a Hugo highlight shortcode as code ([8e98f4a](https://github.com/rvben/rumdl/commit/8e98f4afd67dac9277e9295692f1df1c4abd7a31))
- **MD063**: keep the destination of a linked image in a heading ([6566e0a](https://github.com/rvben/rumdl/commit/6566e0a79736bf14c92d1543dff3bc6bd9045f70))
- **MD020**: keep a # that belongs to the heading text ([44de005](https://github.com/rvben/rumdl/commit/44de00510a483bca008dd08fc47e13b68ed8c182))
- **config**: apply inline severity overrides to lint diagnostics ([199ed3a](https://github.com/rvben/rumdl/commit/199ed3a782380a54845b69c8efdf8ccc4b59c07c))
- **cli**: preserve explicit settings and rule examples in command output ([43ac95a](https://github.com/rvben/rumdl/commit/43ac95a9dc3f0d33e1c04a18214bbc547bfe1e01))
- **python**: run the installed wheel binary with python -m rumdl ([5c18e28](https://github.com/rvben/rumdl/commit/5c18e282830b191c2ed56dcd8bd8a2c79fb97e99))
- **cli**: show full rule documentation from any directory ([78f634d](https://github.com/rvben/rumdl/commit/78f634dbb5971ffa5f7694a17d65775b3463a581))

### Performance

- **MD013**: search a long line for a break only once ([87b7303](https://github.com/rvben/rumdl/commit/87b730324655aba8b723116c946143e877422912))

## [0.4.3](https://github.com/rvben/rumdl/compare/v0.4.2...v0.4.3) - 2026-12-20

### Added

- **MD051**: add Forgejo heading anchors (#1114) ([3971150](https://github.com/rvben/rumdl/commit/39711502e33cc457916482f8b2dcf062ea955cea))
- **MD102**: add the opt-in link-boundaries rule (#1080) ([8612d86](https://github.com/rvben/rumdl/commit/8612d86b6f90b7d379e2f473c89dcf4aaf0e58ad))
- **MD088**: normalize reversed prime marks ([5dc9e89](https://github.com/rvben/rumdl/commit/5dc9e890a43a119e557db46c6bb7cc8049b0f5db))
- **init**: open generated config files with a schema directive ([34d331f](https://github.com/rvben/rumdl/commit/34d331f1585f788071c6ccda77297ec0fc692cf7))
- **MD101**: align closing code fence indentation with the opening fence ([8440c62](https://github.com/rvben/rumdl/commit/8440c6238e83b4e7a6c1394c2bce2af7e2e7fbeb))
- **MD057**: add ignore-patterns to skip link destinations by regex ([c0ab029](https://github.com/rvben/rumdl/commit/c0ab02937f1f9be7e4835b5bdb06386f4d2107be))

### Fixed

- **npm**: install the x64 binary for emulation on Windows 11 on Arm ([9ea1423](https://github.com/rvben/rumdl/commit/9ea14234bcdb92f9f099da47dbb124d2a188e8b3))
- **mdx**: preserve custom heading IDs during formatting and editor selection ([3f97fc0](https://github.com/rvben/rumdl/commit/3f97fc018d8a905150d263562e3b4870058b9375))
- **MD051**: recognize escaped and pipe-delimited custom heading IDs in MDX (#1119) ([0103c76](https://github.com/rvben/rumdl/commit/0103c76a8dd638704718920daf7ecb788b5074fa))
- **MD101**: check standalone MyST directives and preserve literal examples ([a158844](https://github.com/rvben/rumdl/commit/a158844091ed17c2ce45dddc6d296288cd5a914d))
- **MD051**: match Forgejo heading sources and unique IDs ([d100251](https://github.com/rvben/rumdl/commit/d10025178cc69d94e40230cf60622201f05e87fe))
- **output**: escape Azure Pipelines logging command values (#1115) ([4c54459](https://github.com/rvben/rumdl/commit/4c54459ea4f0ce7249d0798cdf0263eb14fcccb1))
- **cache**: resolve the default cache directory from the working directory with an explicit config (#1099) ([d5fba03](https://github.com/rvben/rumdl/commit/d5fba038df50d275a3043ecc486b8832745c2283))
- **ci**: stop flagging complete dependency reports as failed ([236768a](https://github.com/rvben/rumdl/commit/236768a2e03d65f4bf20df36522a85dab2460268))
- **MD034**: read template regions as their expansion when finding bare URLs ([600043d](https://github.com/rvben/rumdl/commit/600043da09ea37cae0a8d0b67aa5f6719e4cd846))
- **MD013**: keep the first line of a task item within the limit ([85985ff](https://github.com/rvben/rumdl/commit/85985ff68809378a3755df683a8c47cc9153b27e))
- **MD085**: leave paragraphs that open at code indentation alone (#1098) ([592e6ef](https://github.com/rvben/rumdl/commit/592e6efe8238e4b4d9a4db943592d45a9e9d5957))
- **utils**: compare trimmed length in parse_single_char (#1097) ([c833e0f](https://github.com/rvben/rumdl/commit/c833e0fd4e45ceb661421eedf141c2e3b5f93f1f))
- **output/sarif**: keep relative paths with a colon relative (#1094) ([a5e0852](https://github.com/rvben/rumdl/commit/a5e08529d65be8d51905724adafc9a8f83527fe1))
- **lsp**: strip link titles after any whitespace (#1090) ([b3ef7ff](https://github.com/rvben/rumdl/commit/b3ef7ff827d3d9366c9bfcdfac3ca9d2027b40d4))
- **utils**: handle a tab after the final blockquote marker (#1085) ([97282da](https://github.com/rvben/rumdl/commit/97282da0d11f0a1c2a9cbc8725175f96070f88e4))
- **MD005**: expand tabs to 4-column stops for list indentation (#1101) ([c61ad70](https://github.com/rvben/rumdl/commit/c61ad70eb27e0f4184b07268eeddb861946bccde))
- **MD023**: leave a heading indented with its JSX component ([2177d94](https://github.com/rvben/rumdl/commit/2177d94005d62b629781918d10d8b63c18e39154))
- **MD035**: keep a divider's indentation inside a JSX component ([e013384](https://github.com/rvben/rumdl/commit/e01338441654dba1cbba3218f2eb6615fd0d0d57))
- **lint_context**: read an indented thematic break inside a JSX component ([a5c9cec](https://github.com/rvben/rumdl/commit/a5c9cec4182773b17e6faa4f63b6299c9559c07b))
- **MD007**: measure a list inside a JSX component from its own column ([bd54379](https://github.com/rvben/rumdl/commit/bd543790cbdafe592930797d046b98ab1a8070f4))
- **MD004**: pick sublist markers by list depth, not indent width ([fbc6705](https://github.com/rvben/rumdl/commit/fbc67055a49b3f8e6e5ecb72dde00f59f783f80a))
- **MD013**: read an all-caps word as an acronym, not a default abbreviation ([c7f7c0b](https://github.com/rvben/rumdl/commit/c7f7c0b7a583a96a112710b5ddd7f07eb2034d2c))
- **MD013**: keep a callout marker line apart from its body in any case ([090b36e](https://github.com/rvben/rumdl/commit/090b36e7affe2036d63c84fe3288b3c760588be3))
- **MD033**: offer a fix only where the Markdown renders the same ([8b99c0e](https://github.com/rvben/rumdl/commit/8b99c0e0cd5773ef4b2bcefeaa738d915bfe776c))
- **MD013**: resume semantic breaks after wrapping and preserve Markdown structure ([19087f5](https://github.com/rvben/rumdl/commit/19087f59806850d26e0392e321a6695434fbad6a))
- **exclude**: match only directories when a pattern ends in a slash ([a293fc5](https://github.com/rvben/rumdl/commit/a293fc50db0709671a813ebe11cacd2667a2a66f))
- **MD033**: convert tags touching a wrapper and keep words apart ([64b7b28](https://github.com/rvben/rumdl/commit/64b7b28ffa6db5bdd7d1ff3785f0b0a8a12d396b))
- **obsidian**: preserve commented examples and isolate hidden references ([bac38d2](https://github.com/rvben/rumdl/commit/bac38d28004c413bde2f15ffd7435d5ec00a8347))
- **MD014**: preserve literal shell examples and edit each block once ([f2458f7](https://github.com/rvben/rumdl/commit/f2458f746187dd718ff41ac45658724386da195e))
- **mkdocs**: preserve literal markup when rewriting links and images ([db937b1](https://github.com/rvben/rumdl/commit/db937b18d78cd1620dc8046773ce74a459ce4833))
- **obsidian**: preserve hidden Markdown and ignore hidden directives ([f73a876](https://github.com/rvben/rumdl/commit/f73a876be7f02644fe10f7a8ede6d06393395a1e))
- **obsidian**: keep hidden fences out of code formatting ([e23113a](https://github.com/rvben/rumdl/commit/e23113aed387519ddec3e167e6ccb1cc8892ed6f))
- **parser**: isolate front matter fences from Markdown body code ([79f14c4](https://github.com/rvben/rumdl/commit/79f14c4dbebb9e1d6f560be7c4e007898027483e))
- **lsp**: keep ignore comments out of code examples ([916e15a](https://github.com/rvben/rumdl/commit/916e15a93c44bc17cdd28db8e92c650b6f4eb0c5))
- **MD013**: keep manual reflow out of code blocks and headings ([27346f2](https://github.com/rvben/rumdl/commit/27346f25a044d8b3b100d20a139284e3bf5789db))
- **MD013**: reflow quoted paragraphs after hard breaks ([155382d](https://github.com/rvben/rumdl/commit/155382d27a9ffab11f2b8d34729ce37d5b01b69b))
- **lsp**: offer one MD013 reflow action per paragraph ([0316270](https://github.com/rvben/rumdl/commit/03162707624a044b147fbacdb56c6ddbd3ffc6e2))
- **lsp**: preserve mixed line endings and index quick fix positions ([f356748](https://github.com/rvben/rumdl/commit/f356748982788e03ddbf5816e564cd62cbd58a0b))
- **MD013**: preserve paragraph boundaries and batch editor reflow ([f508846](https://github.com/rvben/rumdl/commit/f5088462759b272822ea251a14ad135f0ce00624))
- **config**: accept documented aliases in per-file-flavor (#1095) ([3da86a4](https://github.com/rvben/rumdl/commit/3da86a457f6b09570e9678607957e3dee043b145))
- **MD054**: preserve inline code when math changes link boundaries ([59288b2](https://github.com/rvben/rumdl/commit/59288b20322a895cb6168da4cd7e48dba271e4e6))
- **MD054**: keep generated definitions from resolving literal references ([be63bba](https://github.com/rvben/rumdl/commit/be63bba4bb6cb8fa1ecaa9fed9e9a4414764f3b7))
- **output/junit**: keep warnings from duplicate paths in the batch report ([4fc1ed3](https://github.com/rvben/rumdl/commit/4fc1ed3fac1623c7f99968374db538fcb4ce7abc))
- **junit**: escape rule names in failure types (#1092) ([b825cee](https://github.com/rvben/rumdl/commit/b825cee6910288e14f93a41788d02bbc8c912b0e))
- **lsp**: handle non-ASCII rule names in diagnostics (#1093) ([481873c](https://github.com/rvben/rumdl/commit/481873c93ab59f9ab66ed184954008b106009ccb))
- **MD057**: compact only verified Markdown destinations ([c8e7f54](https://github.com/rvben/rumdl/commit/c8e7f54450054634ca3b87b9231990314372a7e9))
- **parser**: preserve image descriptions containing literal brackets ([dda98d3](https://github.com/rvben/rumdl/commit/dda98d335d6e61dca00cd12c808866a3aa6f619d))
- **cli**: use the same fixable rules for diagnostics, formatting and caching ([5d56a77](https://github.com/rvben/rumdl/commit/5d56a7717db554aede47a6218b98030a0caa4867))
- **config**: honor the all keyword in fixable and unfixable ([8a95e80](https://github.com/rvben/rumdl/commit/8a95e809126c6355884114583c641a4ecb886a1c))
- **config**: apply only CLI overrides that were actually set ([8080503](https://github.com/rvben/rumdl/commit/8080503f1bf192e1ea98cd59c1ec06478c5fa13c))
- **MD063**: preserve CRLF line endings when fixing headings (#1089) ([d0dd439](https://github.com/rvben/rumdl/commit/d0dd439c02be35875d17271a237e718f61d99cf4))
- **lint**: detect indented blockquotes in the category prefilter (#1086) ([fc6aafa](https://github.com/rvben/rumdl/commit/fc6aafa1bdefa131e4707a2d191d26c538e9f3bc))
- **MD072**: respect inline disable comments when sorting keys (#1083) ([2860d97](https://github.com/rvben/rumdl/commit/2860d975c8fa485c7fad93e9d2a300f86039a7d9))
- **MD099**: respect inline disable comments when replacing entities (#1082) ([b318e92](https://github.com/rvben/rumdl/commit/b318e92769553252ac767a889310ff385ea9653b))
- **MD012**: preserve code in an unclosed fence after blank lines (#1084) ([1f6b15d](https://github.com/rvben/rumdl/commit/1f6b15d987731df78edd2489966baa73aa20ed93))
- **MD039**: preserve link targets and quote markers when trimming labels ([0464cf4](https://github.com/rvben/rumdl/commit/0464cf4e66cea88b51b0e5c532e7e977ff3ac65a))
- **MD062**: limit whitespace edits to link and image destinations ([7a64e39](https://github.com/rvben/rumdl/commit/7a64e39507d37b0d09cd7261b0f73a1822a5d1af))
- **MD089**: keep CJK spacing edits outside inline code ([215df8a](https://github.com/rvben/rumdl/commit/215df8a898689c36691fc40f99a22434315231a7))
- **MD088**: preserve inline code across math delimiters ([0862495](https://github.com/rvben/rumdl/commit/0862495a11b6b1f996da24c21af8606bd4f30632))
- **MD039**: protect literal code and backslashes when trimming labels ([e372fca](https://github.com/rvben/rumdl/commit/e372fca8f7178b9f6e979e905e505edb8d3ae385))
- **MD064**: preserve inline code across math delimiters and report character columns ([043c088](https://github.com/rvben/rumdl/commit/043c0888c6e9520ad04b24a87bbaf06a7ea6282d))
- **cli**: check cross-file links against successfully written edits ([e11e708](https://github.com/rvben/rumdl/commit/e11e70852c60b078b6a569e5ba761d8aac14bd24))
- **fmt**: protect file permissions during atomic replacement ([3d8019d](https://github.com/rvben/rumdl/commit/3d8019dcecfd1ce9587254e758b09edbcb83b6a2))
- **MD054**: reuse no Pandoc definition a later one of its label shadows ([3475dbe](https://github.com/rvben/rumdl/commit/3475dbed5b1f712df2bcac7d14e724468aeb64c0))
- **MD054**: write no reference a neighbouring bracket joins ([f3f7ea0](https://github.com/rvben/rumdl/commit/f3f7ea00de48d3f393b037120f87de560b692fe3))
- **mkdocs**: end an HTML element at an end tag with text after its name ([4983322](https://github.com/rvben/rumdl/commit/498332247c5643d27016cefb7be8647c6c9b72cc))
- **MD054**: reuse no definition Pandoc gives attributes ([638890b](https://github.com/rvben/rumdl/commit/638890ba6e35c3539e14dc89731a3fe730b2d136))
- **MD054**: write no MkDocs definition with a label Python-Markdown misses ([f1830ee](https://github.com/rvben/rumdl/commit/f1830ee2b8bae2681b53af69371cf278538ab1a8))
- **lint_context**: read no reference definitions in front matter ([88a1b4b](https://github.com/rvben/rumdl/commit/88a1b4bd23d139c8f11cd15a976d3c3c7100c61a))
- **MD054**: leave links alone whose destination the flavor reads differently ([08ef1cc](https://github.com/rvben/rumdl/commit/08ef1cc31278a900c353869d772e636a9d38336b))
- **MD054**: write no backslash escape that Python-Markdown or kramdown keeps ([27f770f](https://github.com/rvben/rumdl/commit/27f770fb4ed7fde773ca3f79a48f331c76dbbfc9))
- **MD054**: write autolinks only for schemes the flavor links ([1b9e02b](https://github.com/rvben/rumdl/commit/1b9e02bbdcf8b9d908dfa045a8606490d62e3222))
- **MD054**: reuse no definition a setext underline turns into a heading ([da960a5](https://github.com/rvben/rumdl/commit/da960a5ed197e9ab6912ae4bbab98c669ff2f4cf))
- **MD054**: reuse no definition kramdown reads as HTML or paragraph text ([dc8509a](https://github.com/rvben/rumdl/commit/dc8509a0d3ffee4202bdc579ecdf3310ca09fdf0))
- **MD088**: leave quotes inside template code unfixed ([149c2cd](https://github.com/rvben/rumdl/commit/149c2cd99f01d90400c3ef435d743f3f7b5c8b30))
- **MD088**: leave quotes inside attribute lists unfixed ([f51b830](https://github.com/rvben/rumdl/commit/f51b830e886ab8fcce8c857f804f4c68de3794a7))
- **MD053**: do not count the text of an inline link as a usage ([e572401](https://github.com/rvben/rumdl/commit/e57240156aa9fb27160fab2708baa6921616cc4a))
- **MD054**: compare decoded destinations when reusing a definition ([2101894](https://github.com/rvben/rumdl/commit/2101894c78538df6c969303533c80c5ce299d890))
- **lint_context**: read link reference definitions as the parser does ([e37f738](https://github.com/rvben/rumdl/commit/e37f738af0b3885246e89ad6b31e78e2910a0d57))
- **MD088**: leave quotes inside HTML and JavaScript unfixed ([1356812](https://github.com/rvben/rumdl/commit/13568122a1f82e91af5ff5ce387ad2ca1728ae79))
- **config**: preserve inherited TOC indentation in exported defaults ([1da4f6b](https://github.com/rvben/rumdl/commit/1da4f6b97acebdf5c0ed4768fd58fd9cb0d15eb4))
- **MD074**: report directory nav entries as not found ([6eca21d](https://github.com/rvben/rumdl/commit/6eca21d1e790577f39f74fc00cbcd37325c3dc66))
- **lint_context**: match reference labels the way CommonMark does ([ef45de4](https://github.com/rvben/rumdl/commit/ef45de49d7aa08aea604d9bcba66e5860236584f))
- **MD022**: keep the fix in sync with the front-matter exemption (#1079) ([5d4f99e](https://github.com/rvben/rumdl/commit/5d4f99e1ff6a3ae37ac9ea27cbbbda3ba1423d3d))
- **MD091**: normalize reference labels before resolving (#1077) ([d04e9ed](https://github.com/rvben/rumdl/commit/d04e9edc052203937d9a8f6b5be7c9c88c8cffc0))
- **MD071**: preserve CRLF line endings when fixing (#1076) ([ddbee9a](https://github.com/rvben/rumdl/commit/ddbee9a54df869678e86b0cb148a87664e9ace60))

### Performance

- **discovery**: share enclosing repository scans across documents ([e87c5f2](https://github.com/rvben/rumdl/commit/e87c5f26e99b4998791b380ce7292a0fd88c5a3a))
- **lint**: bound encoding reports and index heading and math checks ([67942d6](https://github.com/rvben/rumdl/commit/67942d67935d6ca2ab80619e3006ba393167cac0))
- **lsp**: batch quick fixes and skip unrequested code actions ([9442a39](https://github.com/rvben/rumdl/commit/9442a3923ebb6c9a38e562767cbdbff2556198a0))
- **MD061**: avoid rescanning code spans and Unicode line prefixes ([985aa53](https://github.com/rvben/rumdl/commit/985aa53335ab0e8a08a3c6526b4fce3c0ecbf40f))
- **lint_context**: scan primary code spans once across containers ([25a0d50](https://github.com/rvben/rumdl/commit/25a0d5068b9cf037342fe0fe8c67b7415b0e373f))
- **myst**: scan HTML blocks once when detecting targets ([b2f6caa](https://github.com/rvben/rumdl/commit/b2f6caaacf443e183b76fc8359692a384855fc94))

## [0.4.2](https://github.com/rvben/rumdl/compare/v0.4.1...v0.4.2) - 2026-12-11

### Added

- **lsp**: report where a document's configuration comes from ([0f0a43d](https://github.com/rvben/rumdl/commit/0f0a43dba47778a507b4628b235b86be60b9b981))

### Fixed

- **MD057**: recognize backtick-wrapped ExDoc link destinations ([5d71454](https://github.com/rvben/rumdl/commit/5d71454c9a3881876ba4d05f7c9e3645154b2083))
- **lint_context**: end a multi-line `<pre>` or `<script>` block at its end tag ([35ce593](https://github.com/rvben/rumdl/commit/35ce593b6e99d06b7aa09814b1e5e3722dad0934))
- **MD013**: indent to the content column a tab after the marker reaches ([5df0bd1](https://github.com/rvben/rumdl/commit/5df0bd1dbb14aa9882ea04b1be5bd061d6f2a6da))
- **MD013**: keep text after a block in a task item a paragraph ([5ac7119](https://github.com/rvben/rumdl/commit/5ac7119355f4819863171cdde75278c44ab0b963))
- **MD013**: keep a thematic break out of the reflowed paragraph ([4e08c10](https://github.com/rvben/rumdl/commit/4e08c1007c40208a2a93805ba9139bf5d5f9d9bb))
- **MD004**: keep a list marker whose rewrite would make a thematic break ([7d6fe86](https://github.com/rvben/rumdl/commit/7d6fe861c1c75cfc97275f098067ea815ea79fc9))
- **MD013**: show how to enable wrapping when it clears a warning ([e6585eb](https://github.com/rvben/rumdl/commit/e6585eb838f541411d78e3ff93aaef5d01832ffa))
- **MD060**: respect MD013 disable and enable precedence ([7261369](https://github.com/rvben/rumdl/commit/7261369ee1a1471196435226977f4f81a3aa96ad))
- **MD013**: accept inline reflow-mode aliases ([1e3d7eb](https://github.com/rvben/rumdl/commit/1e3d7ebb8562f5f1f22f6d6811ffa12b3774a008))
- **MD035**: check dash rules that follow code blocks, headings and lists (#1072) ([a41bb55](https://github.com/rvben/rumdl/commit/a41bb551909fd98017fb9c90a30c06a93b905404))
- **anchors**: decode character references and escapes in GitHub anchors (#1068) ([d6d2bf0](https://github.com/rvben/rumdl/commit/d6d2bf0a7f738be9c2163db20b390d18241a01b8))
- **mkdocs**: keep an admonition below an indented comment in its list item ([459f63d](https://github.com/rvben/rumdl/commit/459f63d3f6158db92771fe55cc6993ffab86a3c0))
- **MD074**: guard one-character quoted YAML values (#1067) ([cc74ac3](https://github.com/rvben/rumdl/commit/cc74ac3449a939b9e802669d6bc205b542a9a4de))
- **anchors**: truncate oversized headings at a UTF-8 char boundary (#1062) ([af8f621](https://github.com/rvben/rumdl/commit/af8f62180f7ee1bfa0a21b6e309bf92df405337a))
- **lsp**: drop cached per-file configs on every reload, even mid-resolve ([e12b0d8](https://github.com/rvben/rumdl/commit/e12b0d84472daebc6bd92bf1ff8cfcc90993d481))
- **lsp**: reload a config named with --config or configPath when it changes ([7a672ad](https://github.com/rvben/rumdl/commit/7a672adf7d56d227b1cc13c72bbb9d96468a5ee9))
- **lsp**: apply edits to every markdownlint config name discovery reads ([d563738](https://github.com/rvben/rumdl/commit/d563738b403071a0865e09a37d688eec9ba974c2))
- **lint_context**: read MDX lists and breaks indented under a paragraph ([a0d8bb5](https://github.com/rvben/rumdl/commit/a0d8bb55ab88e3205e41a911bbedb49d325a1fc0))

## [0.4.1](https://github.com/rvben/rumdl/compare/v0.4.0...v0.4.1) - 2026-12-08

### Added

- **MD052**: name a definition that continues a paragraph ([244ae56](https://github.com/rvben/rumdl/commit/244ae56f53dbb98774571a22aa6798c252873705))

### Fixed

- **MD053**: check definitions inside blockquotes and nested list items ([7179df9](https://github.com/rvben/rumdl/commit/7179df9f615ead8bd241be57d842a390290e3e00))
- **MD053**: report unused wrapped link reference definitions (#1060) ([5311abc](https://github.com/rvben/rumdl/commit/5311abc04562725fa87c705a9ef606d7f03b37ef))

## [0.4.0](https://github.com/rvben/rumdl/compare/v0.3.11...v0.4.0) - 2026-12-08

### Breaking Changes

- Rust callers that construct `MD060Config` with every field must add `empty_cell: rumdl_lib::rules::EmptyCell::Single` or end the literal with `..Default::default()` ([316d600](https://github.com/rvben/rumdl/commit/316d6000845e7c83363837a8058c4c1e602db3f1))

### Added

- For Mintlify projects, set `empty-cell = "padded"` under `[MD060]` with `style = "compact"` and the default padding width of 1 to write empty cells as `|  |`. The default `single` setting writes `| |`, matching mdformat.
- **config**: detect the mkdocs flavor from mkdocs.yml and zensical.toml ([9cc6fd5](https://github.com/rvben/rumdl/commit/9cc6fd5138851739bf835f82c72a3a8099c0ca66))
- Enable MD099 to prefer literal Unicode characters over safe HTML character references. Enable MD100 to flag likely unnecessary punctuation escapes in prose ([0344cc0](https://github.com/rvben/rumdl/commit/0344cc0f42ffe0db438054c84fa4c9375af275b9))
- Enable MD098 to flag disable comments that omit rule selectors ([9d52da1](https://github.com/rvben/rumdl/commit/9d52da1b160a95e094afed3d2be637ea4d5b863e))

### Fixed

- Require serde_json 1.0.157 or later to address JSON validation and stack overflow advisories ([2da04ed](https://github.com/rvben/rumdl/commit/2da04edc90715d4efb28500b578003c73dc51ddd)).
- **lists**: use parser ownership to format nested and MDX lists ([99fa479](https://github.com/rvben/rumdl/commit/99fa479f2dd91aa1ed5c563066082df4a0bedc18))
- **tables**: preserve row prefixes during table repairs ([f18c4d0](https://github.com/rvben/rumdl/commit/f18c4d0cede093044624103baa494f949078ced6))
- **MD060**: preserve table indentation inside JSX components ([d3a041d](https://github.com/rvben/rumdl/commit/d3a041d8c770ddd50fe433dc697761c5dfd9dd4b))
- **MD013**: preserve sibling list items after fenced JSX examples ([225e93e](https://github.com/rvben/rumdl/commit/225e93e78d167be5d3eb196825d438fc25b956cc))
- **myst**: keep targets attached to tables and fences ([6832628](https://github.com/rvben/rumdl/commit/6832628bc3c8ad821515a27fcfc69d3efdbd5e0a))
- **MD044**: key the violation cache by flavor ([741f79d](https://github.com/rvben/rumdl/commit/741f79dcaa680be337fa3ae3189aa19bacee1ea2))
- **MD052**: recognize reference definitions after Jinja control tags ([b6393f1](https://github.com/rvben/rumdl/commit/b6393f14a472ab334aef519f91d5f7ef8cca976b))
- **lsp**: find the reflow action's inline MD013 settings by the document's flavor ([0c527f2](https://github.com/rvben/rumdl/commit/0c527f2ff77aa1f389d261b353199f73c383f3a6))
- **lsp**: select files without the discovered config under editorOnly ([029c2e4](https://github.com/rvben/rumdl/commit/029c2e499064083c69bbffd1673e2c1bff256e5a))
- **lsp**: offer fence languages by the MD040 settings diagnostics use ([b6ed0d0](https://github.com/rvben/rumdl/commit/b6ed0d0bcbdeee8c26aed832c06d88f9f99efb02))
- **lsp**: read no config file under rumdl server --no-config ([b638f2b](https://github.com/rvben/rumdl/commit/b638f2b4232c8cd729252caf0b35666482f50f06))
- **lsp**: ignore the discovered config under editorOnly without editor settings ([7d7725f](https://github.com/rvben/rumdl/commit/7d7725f9e6ff5a821f721f3a0f21b6f6b18daa0d))
- **cache**: key cached reports by the file's flavor ([62889f2](https://github.com/rvben/rumdl/commit/62889f27ddeacbdff6969228b0dacf79ed522b06))
- **MD007**: apply MkDocs list indentation to per-file-flavor files ([03c33b1](https://github.com/rvben/rumdl/commit/03c33b1c7666cdb174b9f2b730993fb3c029482a))

## [0.3.11](https://github.com/rvben/rumdl/compare/v0.3.10...v0.3.11) - 2026-12-05

### Added

- **check-assets**: accept a single directory and an --exclude flag ([4f6dd60](https://github.com/rvben/rumdl/commit/4f6dd608bee6661c69702558d892a8dad879b8ca))
- **MD097**: flag inline formatting in pipe table headers ([f2ac1e5](https://github.com/rvben/rumdl/commit/f2ac1e50bce9e8d073abf8ea58408e53c937ebaa))

### Fixed

- **config**: align MD044 defaults and clarify rule documentation ([f1c771e](https://github.com/rvben/rumdl/commit/f1c771e22d52c12972d459be736f7db57daf057e))
- Preserve JSX blocks, code fences, and table-adjacent MDX comments during formatting ([9a352cd](https://github.com/rvben/rumdl/commit/9a352cd0e11bd2ee51ba01fa3342f2d21e4aa762))
- **MD026**: check trailing heading punctuation before inline HTML comments ([9a352cd](https://github.com/rvben/rumdl/commit/9a352cd0e11bd2ee51ba01fa3342f2d21e4aa762))
- **MD013**: recognize Japanese commas as semantic line-break points ([9a352cd](https://github.com/rvben/rumdl/commit/9a352cd0e11bd2ee51ba01fa3342f2d21e4aa762))
- **mkdocs**: preserve admonition boundaries during autofix ([7b3d918](https://github.com/rvben/rumdl/commit/7b3d918b5a746ed1ac12003bcc39a2eb09601de9))
- **mkdocs**: lint rendered bodies of compact admonitions ([e72e590](https://github.com/rvben/rumdl/commit/e72e5903bb4a21907ba2bd0e82599e6189b28ee2))
- **MD013,MD064**: agree on sentence spacing after symbols ([4938d97](https://github.com/rvben/rumdl/commit/4938d97e3116d10a217f2f02eb279534785e072f))
- **MD013,MD064**: use parsed delimiters for sentence spacing ([b07e59f](https://github.com/rvben/rumdl/commit/b07e59f49c4600c89fe7c418fb810f095f05c854))
- **exdoc**: keep shared runtimes available during cleanup ([4ce7cac](https://github.com/rvben/rumdl/commit/4ce7cacb63d0961b03571ca6c84247cd6b9f37ad))
- recognize sentences that end inside emphasis ([aad6b9b](https://github.com/rvben/rumdl/commit/aad6b9b2e8e0c5a244cbb1c6544df2ba72defddf))
- **ci**: reuse the SchemaStore pull request across releases ([b545380](https://github.com/rvben/rumdl/commit/b5453805129ab3961209f14566114da0193a236c))

## [0.3.10](https://github.com/rvben/rumdl/compare/v0.3.9...v0.3.10) - 2026-11-29

### Fixed

- **rules**: handle MkDocs list indentation, figure IDs and pipe prose ([3000b21](https://github.com/rvben/rumdl/commit/3000b217f5a686e128a958b13abbdaad1b79ced7))
- **config**: accept hyphenated Azure and link modes and the MD025 title pattern alias ([345d526](https://github.com/rvben/rumdl/commit/345d526e24b53bb865d80c120aa8422e6b3ad2ff))

## [0.3.9](https://github.com/rvben/rumdl/compare/v0.3.8...v0.3.9) - 2026-11-28

### Fixed

- **MD010**: preserve recipe tabs across fence language aliases ([7214829](https://github.com/rvben/rumdl/commit/7214829b591cacd3cfe967e03869fad4f464b2f4))
- **MD001**: preserve ExDoc admonitions and tabs when enabled ([4442a15](https://github.com/rvben/rumdl/commit/4442a15efad5e969b47d6bb8abe7c3db3dc2cc26))
- **config**: preserve unset enable in configuration output ([03f7391](https://github.com/rvben/rumdl/commit/03f7391191427ae77d2c3bcd9beef73a65757e91))

## [0.3.8](https://github.com/rvben/rumdl/compare/v0.3.7...v0.3.8) - 2026-11-27

### Added

- **MD009**: add opt-in backslash hard line breaks with `hard-break-style = "backslash"` ([8feb205](https://github.com/rvben/rumdl/commit/8feb2054f26f3130101da43c44e6304523c09938))

### Fixed

- **MD041**: honor configured front matter titles ([4a05b06](https://github.com/rvben/rumdl/commit/4a05b06c78c22719731b989ff6495d414dbcebb0))
- **MD003**: list the `setext` alias in the configuration schema ([3c258b4](https://github.com/rvben/rumdl/commit/3c258b4dfdc4aa16a509a9ccc60dc88eba26072e))

## [0.3.7](https://github.com/rvben/rumdl/compare/v0.3.6...v0.3.7) - 2026-11-26

### Fixed

- **format**: preserve Markdown containers and add opt-in checks ([3b9de26](https://github.com/rvben/rumdl/commit/3b9de26eda11acd7dc2a01913d68ff7408898ec2))
- **MD052**: validate reference labels and definitions ([0ce09f7](https://github.com/rvben/rumdl/commit/0ce09f718dd8b27847f9e54405ecb13c9856a73b))
- **MD007**: track separate lists after ordered items ([ec1c96d](https://github.com/rvben/rumdl/commit/ec1c96dd591ee66b4cf80bdb98cfb2f3192e9724))
- **md044**: accept every configured casing of a proper name ([b44da24](https://github.com/rvben/rumdl/commit/b44da2411de74e94c00b95407313fee9e3ee7102))

## [0.3.6](https://github.com/rvben/rumdl/compare/v0.3.5...v0.3.6) - 2026-11-24

### Added

- **MD034**: add opt-in CJK punctuation handling ([df36147](https://github.com/rvben/rumdl/commit/df361471876d8b68caae20caba57e1a7c376fb31))
- **MD057**: check inline links inside HTML comments behind html-comments ([074bb03](https://github.com/rvben/rumdl/commit/074bb03cedbe7e37554bee3a4edc66813b198db5))

### Fixed

- Respect blank and exclusion-only `include` patterns when updating the language server workspace index.
- **MD034**: preserve protected URLs with CJK punctuation ([4559341](https://github.com/rvben/rumdl/commit/4559341cb516455e89226fc069fefbddd78188e4))
- **MD061**: pick the longest term with valid boundaries ([b6c662e](https://github.com/rvben/rumdl/commit/b6c662e2565c54e00222501c548360d83c422a5d))
- **MD061**: report a term that extends an earlier listed term ([ee42482](https://github.com/rvben/rumdl/commit/ee424821eb1b508e0d197fc5bab0656908908a39))
- **schema**: type MD072 custom key order ([9127bf1](https://github.com/rvben/rumdl/commit/9127bf11bcdb842355688b2433ef6517011bd268))
- **schema**: support both kebab case and snake case for MD072 options ([8713325](https://github.com/rvben/rumdl/commit/8713325c5528980342b20d517fe2a6b08b6002f6))
- **tables**: read a delimiter row inside a code span as code ([0c0a233](https://github.com/rvben/rumdl/commit/0c0a2339ce88d47f3bfece089104d5fe76126c5f))
- **MD077**: keep the fix from turning paragraph text into a block ([d97c8e0](https://github.com/rvben/rumdl/commit/d97c8e0ae6df00dfede4e2dd73bcfab3d15ea1c6))
- **tables**: detect a table whose header row opens with a code span ([6c441a5](https://github.com/rvben/rumdl/commit/6c441a525d2546e4fd4ac301b8556800915845b1))
- **tables**: keep the list context across a lazy continuation line ([61c894e](https://github.com/rvben/rumdl/commit/61c894ed358b3790cf4d36261569a4177702e938))
- **MD077**: align a continuation line that opens with a code span ([94766cc](https://github.com/rvben/rumdl/commit/94766cc81eeedd350335314a8eec459ca962d880))
- **deps**: refresh Rust dependencies for v0.3.6 ([c75c611](https://github.com/rvben/rumdl/commit/c75c611b41e2661971114b123c90b8959539e47b))

### Performance

- **lsp**: convert the ranges of a quick fix in one pass ([5fbdd19](https://github.com/rvben/rumdl/commit/5fbdd190b77aa57767b74dbbf1ef87ec1000a8ce))
- **tables**: scan a lazy line without walking every open list level ([cbeb9c0](https://github.com/rvben/rumdl/commit/cbeb9c06d31e58b579cbf84eaefa10c2ec620177))

### Security

- Update `url` to 2.5.9 to address [RUSTSEC-2026-0592](https://rustsec.org/advisories/RUSTSEC-2026-0592).

## [0.3.5](https://github.com/rvben/rumdl/compare/v0.3.4...v0.3.5) - 2026-11-18

### Changed

- The MSRV policy is now a rolling window: rumdl supports at least the three
  most recent stable Rust releases, and raising the MSRV within that window may
  happen in any release, announced in the changelog. Previously an MSRV raise
  required a minor release. Prebuilt binaries, PyPI wheels and npm packages are
  unaffected.
- Raise the minimum supported Rust version to 1.98 and move the MDX
  JavaScript parser to Oxc 0.159, so projects that embed rumdl alongside
  current Oxc link one copy of the parser. All dependencies, including the
  development and fuzz ones, are upgraded to their latest releases.

### Fixed

- MD076 preserves loose-list spacing when blank-separated blocks inside an item
  or required structural separators keep the list loose, preventing repeated
  formatting changes when used with Prettier (#989).

- **MD013**: leave lines exempted from other rules out of reflow (#1007) ([f0d9004](https://github.com/rvben/rumdl/commit/f0d9004954276eec1905009d62c40df191519464))
- **docs**: readable prose measure and literal CLI flags on the docs site ([853837f](https://github.com/rvben/rumdl/commit/853837f5b98cb2dc0b92504c5c3a9f64c7e913f5))
- **build**: make the CLI allocators optional for library consumers (#1004) ([0f735c2](https://github.com/rvben/rumdl/commit/0f735c2b59e06c045750a1dc2ddbf5a0c279c80a))
- **ci**: refer dependency updates to the current MSRV policy ([9b554e4](https://github.com/rvben/rumdl/commit/9b554e4770e6ea932ca97015e4934e32f423065b))
- **ci**: make dependency refresh complete and reviewable ([a05042c](https://github.com/rvben/rumdl/commit/a05042cfa2901552a90b25321dc73200279bedd5))
- harden frontmatter handling and reference checks ([3ac13d5](https://github.com/rvben/rumdl/commit/3ac13d5a393d558ada6ab142a11123fec4605bea))
- **yaml**: preserve scalar compatibility when parsing YAML ([fb181e6](https://github.com/rvben/rumdl/commit/fb181e6cb830ca4bd13d46c8bc7fe1327d987e12))
- **MD013**: make frontmatter configuration consistent ([73aa9d9](https://github.com/rvben/rumdl/commit/73aa9d9603e0370877fcd55e4a7f4586a6327d36))

### Added

- **MD029**: add the explicit `zero` list style ([b16df44](https://github.com/rvben/rumdl/commit/b16df442a7b00f765d1b30b928b2631e70a58e83))
- **schema**: describe rule options from the config structs (#1000) ([2237c7a](https://github.com/rvben/rumdl/commit/2237c7adf193dcc55cad76cf985d7fd3a50d574a))

## [0.3.4](https://github.com/rvben/rumdl/compare/v0.3.3...v0.3.4) - 2026-11-12

### Breaking Changes

- **Rust library API:** Removed unused helpers and deprecated compatibility wrappers.
  Use `warning_to_code_actions` instead of `warning_to_code_action`. See the
  [cleanup commit](https://github.com/rvben/rumdl/commit/a58150c893dbf93f368abfd4a690433fdaf2f4f9)
  for the complete list of removals.

### Added

- **MD013**: check and reflow frontmatter values (#998) ([c40744c](https://github.com/rvben/rumdl/commit/c40744c0d1ff37d3322a327ec50685a4c4eff7ae))
- **schema**: describe rule sections and option types (#997) ([da0faf7](https://github.com/rvben/rumdl/commit/da0faf791b163ee97d302a9534fb113fa8f8bb83))

### Fixed

- **MD013**: measure frontmatter before Markdown exemptions ([45841ff](https://github.com/rvben/rumdl/commit/45841ff77f709f7f23c4b444e0b67c5b6f919314))
- **schema**: preserve rule aliases and refresh generated options ([4a8e9ef](https://github.com/rvben/rumdl/commit/4a8e9ef4af9e2f0a4d311d78b6807af58389ea30))
- **links**: preserve wrapped reference definition metadata ([45d2fd9](https://github.com/rvben/rumdl/commit/45d2fd962f9f468868e163539e70fc2e16a928b9))
- **MD034**: recognize link definitions whose URL is on the next line (#995) ([2db197f](https://github.com/rvben/rumdl/commit/2db197f9641e9c2ed1ab8a018a7796b87e28695b))

## [0.3.3](https://github.com/rvben/rumdl/compare/v0.3.2...v0.3.3) - 2026-11-10

### Added

- **MD088**: add normalize-spaces option for non-ASCII spaces ([f80566c](https://github.com/rvben/rumdl/commit/f80566c7d5c92b8a77a26348dc1d3961f46e81f6))
- **MD013**: keep two spaces after sentences when reflowing (#979) ([c89b5e6](https://github.com/rvben/rumdl/commit/c89b5e657fbda9c3bd16998111a38511f2820c20))
- **MD022**: add configurable nested heading spacing (#980) ([6387c03](https://github.com/rvben/rumdl/commit/6387c03f5e86366d48795c3f639f7a68b7218612))
- **MD012**: report one warning per blank-line run with its exact range ([20c5727](https://github.com/rvben/rumdl/commit/20c57276426e576c58ef80b3461c88c151d0c3bc))
- **MD051**: name the closest existing anchor when a link fragment is missing ([ef3a0eb](https://github.com/rvben/rumdl/commit/ef3a0eb60375c5b844514780207770da80ad0c95))

### Fixed

- **deps**: update pulldown-cmark to 0.13.6 ([72dea1a](https://github.com/rvben/rumdl/commit/72dea1a31abab9e66ef834adaade73cd1eb36d41))
- **fmt**: keep full analysis when a comment opener is left as text ([f1028e7](https://github.com/rvben/rumdl/commit/f1028e75cd70db1db4ff6045fab87ee3a003246f))
- **MD057**: check the definitions links resolve to, as the parser reads them ([b2bc481](https://github.com/rvben/rumdl/commit/b2bc481a7b75c23427c7b8856effd79be897f3e7))
- **lsp**: rename only the link fragments that name a changed anchor ([2ef8fbd](https://github.com/rvben/rumdl/commit/2ef8fbdecfef4fb29e121e1c52c7b5e76ac4030f))
- **MD051**: check fragments in reference definitions ([b87ee91](https://github.com/rvben/rumdl/commit/b87ee910f1a7565ec0dcdef463c4c22e3b96a69a))
- **workspace**: build the cross-file link index from parsed links ([7918bc4](https://github.com/rvben/rumdl/commit/7918bc428055d00f2d94be594d15343a2f2bf879))
- **parser**: recognize reference definitions only where the Markdown parser does ([fdb95f7](https://github.com/rvben/rumdl/commit/fdb95f715792012747eb754655170706fe473efc))
- **myst**: treat targets, block breaks and comments as structural lines ([1db8e75](https://github.com/rvben/rumdl/commit/1db8e75968aa68d3a656c525d671bb06e2c64090))
- **parser**: lint a tab-indented list in a definition after non-ASCII text ([2c0ac8f](https://github.com/rvben/rumdl/commit/2c0ac8f55f16d9b0ee83fec9b13cb60464be8201))
- **MD048**: pair code fence edits in editor quick fixes ([8e9e300](https://github.com/rvben/rumdl/commit/8e9e300cf6bd392e17904b622ff98041f535222f))
- **MD048**: keep disabled code fences paired ([fb4450e](https://github.com/rvben/rumdl/commit/fb4450e284e77b685a04746e1e390dddfc8c1ef7))
- **MD013**: preserve disabled lines during paragraph reflow ([e647d7e](https://github.com/rvben/rumdl/commit/e647d7e07cf0a9e95751cac9e17a525d1a091679))
- **MD046**: count code blocks from the parser when detecting the consistent style ([2bd9549](https://github.com/rvben/rumdl/commit/2bd95498a6e28976da419a6458d47a20ecb26585))
- **MD052**: bound example sections by parsed headings ([ff8df5f](https://github.com/rvben/rumdl/commit/ff8df5ff0b584e82942c21bd074bb89217247c42))
- **MD013**: keep footnote code blocks verbatim during reflow ([7ca1c09](https://github.com/rvben/rumdl/commit/7ca1c09edd28eae4b72911ed3040510b720b5182))
- **check-assets**: match filenames at boundaries and read sources in their configured flavor ([f94260f](https://github.com/rvben/rumdl/commit/f94260f0fff8a392a901ea130467db4cac2e474e))
- **MD067**: end the out-of-order range at the last definition line ([7b0a6a7](https://github.com/rvben/rumdl/commit/7b0a6a768a3bedd5b30804c78bcb1a0774330344))
- **cli**: skip mimalloc's process-exit cleanup on Windows ([7d09be6](https://github.com/rvben/rumdl/commit/7d09be6a2edf94bd2da24ca5939b966b8297c66e))
- **cli**: join the workspace index drop thread before the check run returns ([dd074bd](https://github.com/rvben/rumdl/commit/dd074bd398b36b8033fd936beb7720345918cf66))
- **lsp**: stop publishing empty diagnostics to pull-diagnostics clients ([82bc966](https://github.com/rvben/rumdl/commit/82bc9661bc11537916e5ff410ffc5c68a73ab431))
- **parser**: treat bracket text without a reference definition as literal text ([56e6610](https://github.com/rvben/rumdl/commit/56e66106394996647dbc769803ca5444188b9325))

### Performance

- **discovery**: probe each parent directory for a repository once per walk ([4c14771](https://github.com/rvben/rumdl/commit/4c14771024531643e809bd96b592f4d1ffcb4a80))
- **output**: serialize JSON warnings without building intermediate values ([a9a5f07](https://github.com/rvben/rumdl/commit/a9a5f079d3db17bb665e6b95831bfbe35a604e51))
- **discovery**: derive walked directory identities from their parents ([4a850d9](https://github.com/rvben/rumdl/commit/4a850d915e759494cd7ef169396faba36c23d82a))
- **workspace**: reuse the cached workspace index without copying or rewriting it ([b8f2e1c](https://github.com/rvben/rumdl/commit/b8f2e1c2183c43d90ee863832f5b878d69741714))
- **discovery**: resolve each walked file once ([3618cd4](https://github.com/rvben/rumdl/commit/3618cd45a1454235927db184db81a0230d960fc0))
- **cache**: build the code-block processor only for hits with tool verdicts ([0f05859](https://github.com/rvben/rumdl/commit/0f05859269e20bc70092cc73c0442c6fe672ca27))
- **discovery**: walk directories in parallel during file discovery ([ba13203](https://github.com/rvben/rumdl/commit/ba13203ad1aac0c6b73cc9b664739ffefd8234f6))

## [0.3.2](https://github.com/rvben/rumdl/compare/v0.3.1...v0.3.2) - 2026-10-28

### Fixed

- Upgrade pulldown-cmark to fix exponential parser event growth and duplicate
  diagnostics after empty wikilink labels (RUSTSEC-2026-0414), and upgrade Tokio
  to address its I/O safety advisory (RUSTSEC-2026-0386). Release publication now
  requires a fresh dependency security audit, including during recovery runs.
- MD087 recognizes inline suppression of heading-capitalization diagnostics,
  avoiding false unused-disable warnings (#973).
- MD022 enforces configured spacing below headings before lists and code fences,
  including when MD031 or MD032 is disabled. Overlapping spacing fixes insert
  the required blank lines only once (#971).
- MD067 can safely reorder complete footnote definitions to match their first
  references. Reordering is atomic, preserves surrounding content and directive
  scope, and leaves ambiguous Markdown or MDX cases report-only (#969).
- MD013 recognizes additional common abbreviations and titles, including numeric
  references with formatted numbers, while preserving sentence boundaries after
  ambiguous units and labels. Sentence-spacing checks share this behavior (#966).
- MD013 preserves meaningful indentation inside multiline code spans following
  a bare list marker when reflowing text.

- **security**: patch parser dependencies and gate release publication ([41d60e1](https://github.com/rvben/rumdl/commit/41d60e1ff6701c2c80ae515f7994b19793bbae80))
- **ci**: install only the tools required by parity checks ([ce014aa](https://github.com/rvben/rumdl/commit/ce014aab5cb71ae44327058a50972030c0555a88))
- **MD013**: preserve code-span indentation after bare list markers ([9cf648f](https://github.com/rvben/rumdl/commit/9cf648ff2d1bbaf0f8f118377810876a77dbbcef))

## [0.3.1](https://github.com/rvben/rumdl/compare/v0.3.0...v0.3.1) - 2026-10-27

### Added

- `rumdl check-assets` reports assets unreferenced in complete Markdown source
  scans, with explicit include/keep globs and text or versioned JSON output.
  Literal filename mentions are kept separately; incomplete scans emit no findings.
- MD022 `lines-above-mode = "exact"` removes surplus blank lines above headings
  while preserving comments and the existing minimum-spacing default (#838).
- Opt-in code-block tool version verification against `uv.lock`, declared
  `pyproject.toml` constraints, or pre-commit/prek hook revisions for Ruff,
  Black, djLint and SQLFluff. Supports automatic source selection and one
  configurable policy for mismatched or unresolved versions.
- MD013 `link-text-punctuation = "trailing"` optionally recognizes sentence
  endings in link text and image alt text while keeping each construct intact.
  When enabled, semantic reflow also preserves detected sentence boundaries
  when merging short lines.
- MD063 `style = "consistent"` infers heading capitalization per document while
  respecting ignored words, proper names, level filters, and inline disables.
- Independent code blocks can share the existing worker pool when error policies
  permit parallel execution, preserving tool order and applying formatted
  replacements together from their original source ranges.
- MD013 `break-words` adds project-specific or localized words to the semantic
  reflow defaults, with case-insensitive Unicode matching.
- **custom-rules**: prototype versioned checker interchange ([602a8f7](https://github.com/rvben/rumdl/commit/602a8f7fe4224c4d9b012f3fd877278501461d72))
- **code-block-tools**: verify pre-commit and prek revisions ([0cfe861](https://github.com/rvben/rumdl/commit/0cfe861a2e71a82c968bad19627d5a0b82d22457))
- **MD096**: add opt-in table sorting by named column ([43a7858](https://github.com/rvben/rumdl/commit/43a78584866c9579c6f21486eeeeb40a21e335ef))

### Changed

- Code-block formatting warnings appear in source order, including single-worker
  runs.
- MD013 semantic reflow joins wrapped list and blockquote prose consistently
  with paragraphs, including items containing only one semantic sentence.
- Reduce silent-formatting work for nested lists and unsupported proof syntax,
  and avoid copying line text while checking Python-Markdown list structure.

### Fixed

- Prevent stack overflows when releasing parsed MDX contexts with deeply
  nested JSX, including headings checked in parallel.
- MD013 sentence reflow uses surrounding context to distinguish technical labels
  (`service A.`, `plan B.`) from name initials (#965).
  A lone initial after a lowercase word (`edited by A. Smith`) can now also split.
  Custom `abbreviations` preserve ambiguous initials globally, including when
  the same letter is used as a technical label.
- Silent formatting applies native bare-URL fixes in continued reference
  definitions and reference labels with empty destinations.
- Silent formatting applies native list-indentation fixes when display-math
  delimiters span blocks and close inside a code span.
- MD013 semantic break words keep offsets in the original Unicode text, avoiding
  incorrect splits after characters whose lowercase forms change byte length.
- MD013 semantic reflow keeps balanced parenthetical asides together during
  sentence detection and counts them as single units in paragraph diagnostics.
  Overlong asides prefer inner sentence boundaries before further width wrapping;
  explicit hard breaks remain separate reflow segments.
- **MD007**: honor start-indent at nested list levels ([fbf3d10](https://github.com/rvben/rumdl/commit/fbf3d10d98c2c1311f1d7139f10caee4ecfcebbc))
- MD005: keep adjacent ordered and bullet lists separate (#970) ([2c1d543](https://github.com/rvben/rumdl/commit/2c1d543bb7f554849b9e12027bfa60be5dcf617d))
- **MD033**: guard HTML conversions with parser byte ranges ([dea14d8](https://github.com/rvben/rumdl/commit/dea14d83d66c2604aa679fc0acd46e388c21c370))
- **docs**: retire AI search and retain keyword search ([f9f4f2e](https://github.com/rvben/rumdl/commit/f9f4f2e8ac6a86139a25b4c0ed6109190bfbf323))
- **MD070**: detect collisions in list items opened on a quoted item line ([21c3149](https://github.com/rvben/rumdl/commit/21c314927080a564a6a6d255ec011f4609e362ee))
- **MD070**: judge nested fences relative to their list item or blockquote ([68dbb3e](https://github.com/rvben/rumdl/commit/68dbb3e9d6d1a9f030570a62797f4ed736375d7b))
- **mdx**: bundle maintained parser and avoid redundant image scans ([c281ade](https://github.com/rvben/rumdl/commit/c281adea82c0755c60c8cf796efe7d2f3d7051cd))
- **MD070**: skip a fence that ends with its list item (#967) ([3be9c0c](https://github.com/rvben/rumdl/commit/3be9c0cdc5e0286868d0fa55dcafa7f0111ce642))
- **MD030**: stop auto-fixing '1.Foo' lines that are paragraph text ([abf05df](https://github.com/rvben/rumdl/commit/abf05df81fcc80d6de8c39c40aca14a57b567166))
- **MD023**: measure headings after quoted items from the quote they sit in ([632c88d](https://github.com/rvben/rumdl/commit/632c88db3f12842099c1123b638cc779331ba4c9))
- **parser**: treat the lines of an HTML block inside a blockquote as raw HTML ([751f025](https://github.com/rvben/rumdl/commit/751f02572d64096e71a49e6cbae1eb71a209d81a))
- **MD044**: preserve filename extension capitalization ([25fef5b](https://github.com/rvben/rumdl/commit/25fef5b2e68cf8d0e756af318092bfba28eb5bb8))
- **code-block-tools**: avoid parsing jq output as diagnostics ([79a3abd](https://github.com/rvben/rumdl/commit/79a3abde466745cec43ad6b5e58d1dc177c105ff))

### Performance

- **MD044**: bound fallback code and link scans ([3dedd68](https://github.com/rvben/rumdl/commit/3dedd6827d6d4dad8d8f98b674d816c4457c8de5))
- **MD044**: index WikiLink destinations once ([f1d5c0f](https://github.com/rvben/rumdl/commit/f1d5c0feb6a44230f8eba93ea766220e66807565))
- **MD044**: reuse URL ranges and character columns ([a19906f](https://github.com/rvben/rumdl/commit/a19906f8948c401577359a80872b07777d7c6413))
- **headings**: retain anchor ranges across plain attributes ([538ecb3](https://github.com/rvben/rumdl/commit/538ecb3822022d9328606aef21919068b68bda82))
- **headings**: bound backtick run rescans ([08a9f4d](https://github.com/rvben/rumdl/commit/08a9f4d7935b06398c8f9c2c9a7dc1dfc7c0572f))
- **headings**: bound image delimiter rescans ([9cb0aee](https://github.com/rvben/rumdl/commit/9cb0aeec90088ee1ede4f22e024f4f3aa08a6b2a))
- **headings**: build anchor display text in linear time ([8945a71](https://github.com/rvben/rumdl/commit/8945a71dc79d68eb5dd052d168a016344170e5a4))
- **headings**: reuse trailing anchor ranges ([fb4af16](https://github.com/rvben/rumdl/commit/fb4af1685715f25386a316bfc9c6ecb57aead12f))
- **MD063**: avoid repeated unmatched tag scans ([1303d3a](https://github.com/rvben/rumdl/commit/1303d3a9c3f95c29cbaffad30ce66ff0e423e433))
- **MD030**: reuse indented block lookups ([7797130](https://github.com/rvben/rumdl/commit/77971301346bcc0cc78be79675238531b59c607d))
- **headings**: sweep opaque ranges during anchor extraction ([80ec3bc](https://github.com/rvben/rumdl/commit/80ec3bc2068e1ccbd3ff0a3d7d8733df8ef8cc79))
- **MD063**: sweep heading regions in source order ([51602e0](https://github.com/rvben/rumdl/commit/51602e0eb63fb9e55b6ef07385bfc1e2b5f5b98b))
- **lint-context**: reuse list continuation indentation ([f0588d4](https://github.com/rvben/rumdl/commit/f0588d456290eb5714ed5e12c3e32ccfae9ba941))
- **MD031**: memoize textual list membership ([9a6a4fd](https://github.com/rvben/rumdl/commit/9a6a4fd2c919ad0109f711b5cc0d3b32b4c52566))
- avoid repeated fence scans in spacing rules ([96f6873](https://github.com/rvben/rumdl/commit/96f68735a5b62770382e9a93e995137ae5a55a66))
- **inline-config**: index directive code ranges ([9415ab6](https://github.com/rvben/rumdl/commit/9415ab60226b048c069e0b012ae91d779f0bbc96))
- **inline-config**: reuse suppression and comment lookups ([692e326](https://github.com/rvben/rumdl/commit/692e326e8653cb0057602f26a5616bb17bda430d))
- **MD077**: index native fence queries ([e8e1749](https://github.com/rvben/rumdl/commit/e8e174993558266d64a03159c57ff72d86d8b18b))
- **MD070**: index fence closure lookups ([37106d6](https://github.com/rvben/rumdl/commit/37106d62b745b779b852dfe3454a689316f12adf))
- **workspace**: reuse link searches and source columns ([f52e95b](https://github.com/rvben/rumdl/commit/f52e95bc1b1fde6c553282aaf4a9973aeed20dbd))
- **MD057**: cache link diagnostic columns ([12ab11b](https://github.com/rvben/rumdl/commit/12ab11bd45214514fa0c2c6e211f993f44e282a3))
- **MD093**: cache heading warning columns ([8a23e39](https://github.com/rvben/rumdl/commit/8a23e39e2de7e9f4cf2583565a859c031f153381))
- **MD084**: cache fix offsets and defer Unicode formatting ([e4cdbce](https://github.com/rvben/rumdl/commit/e4cdbcedb54ffbb85c2e64eb98e330620cf4fac2))
- **parser**: index heading link exclusions ([e7a5ec6](https://github.com/rvben/rumdl/commit/e7a5ec6c0f38ecfbbe163422f859617be25ec567))
- **MD089**: index image links and warning columns ([6c38dc2](https://github.com/rvben/rumdl/commit/6c38dc2bb027f5fd9b28d4730be78abffa7658c2))
- **MD095**: reuse indexed source positions ([93515db](https://github.com/rvben/rumdl/commit/93515db93b53a09c785723f7e477d798b75b226c))
- **parser**: index comment exclusions and line containment ([87f6930](https://github.com/rvben/rumdl/commit/87f69308a9181edb693f75080914fb54cad0976d))
- **MD049**: cache markup exclusions and source columns ([1fb5463](https://github.com/rvben/rumdl/commit/1fb5463598ff90d62a9c10ac162590484d762b09))
- **MD037**: index warning exclusions and columns ([e5984c1](https://github.com/rvben/rumdl/commit/e5984c14f5e0d610b408e119da1fcd1fdc3a20b4))
- **emphasis**: bound delimiter pairing searches ([ef1e7c2](https://github.com/rvben/rumdl/commit/ef1e7c2b6983a61f1ed6a63d83e5d0ad0da1d3b8))
- **emphasis**: index skip checks and source columns ([f612dd0](https://github.com/rvben/rumdl/commit/f612dd022ffbfaddaf355076682240e4913c5d1c))
- **MD054**: reuse parsed diagnostic positions ([2102f60](https://github.com/rvben/rumdl/commit/2102f603ce769aa22262d2584c680395dc6013b6))
- **MD054**: avoid quadratic fix preparation ([09873a9](https://github.com/rvben/rumdl/commit/09873a9901c90f3fd888f9caeba713f8eaa5eef6))
- **MD033**: index allowed-inside regions ([ebb66a5](https://github.com/rvben/rumdl/commit/ebb66a56a8f2f07c58b4070fa1b9693e005fe83a))
- **MD033**: avoid rescanning diagnostic line prefixes ([a4f4cdd](https://github.com/rvben/rumdl/commit/a4f4cddcf77e2d1f2de32a38882ebf1953eddc46))
- **parser**: reuse column indexes for inline elements ([a4abcc4](https://github.com/rvben/rumdl/commit/a4abcc410866668b6463db728930b34072a7db53))
- **parser**: index link columns on long lines ([143b17d](https://github.com/rvben/rumdl/commit/143b17db003843fafa502a05b4147cebce1d749c))
- **MD034**: avoid quadratic scans on URL-heavy lines ([5513676](https://github.com/rvben/rumdl/commit/551367628f2bbf1e2d8544dfab1c026dae629d24))
- **stdin-batch**: avoid rebuilding declared link targets ([e4b902d](https://github.com/rvben/rumdl/commit/e4b902d6deb24047ac4615866db4d304a5811c3c))

## [0.3.0](https://github.com/rvben/rumdl/compare/v0.2.79...v0.3.0) - 2026-10-17

### Changed

- **2.4–4.7× faster `rumdl fmt`** than 0.2.79 on frozen documentation
  snapshots: Cargo (99 files) 4.7×, MkDocs Material (85 files) 2.6×, and
  Ruff (16 files) 2.4×. Reusing parsed Markdown and shared source analysis
  reduces repeated work. Speedups compare median elapsed times from 31 paired
  runs after five warmups on Apple M6: ordinary Rust 1.96.0 release builds,
  default threads, warm filesystem cache, and `--no-config --no-cache --silent`
  (`--flavor=standard` for Cargo/Ruff, `--flavor=mkdocs` for MkDocs Material).
  Output includes the correctness fixes listed below and can differ from 0.2.79.
- Code block tools are supported and remain opt-in. Missing tags, missing
  active-mode tools and invocations with no tools checked are ignored by default.
  An omitted unknown-tag policy inherits `on-missing-language-definition`,
  preserving existing strict configurations. Valid internal cached checks count
  as checked; applicable external tools rerun to reflect changes in their own
  configuration and environment.
- `on-missing-language-definition = "warn"` now reports uncovered languages;
  previous releases treated it as `ignore`.
- Executable lookup remains system-only by default. Per-binary preferences can
  opt into nearest-first project lookup bounded by repository/configuration
  boundaries, including hoisted workspace installations.
- MD037 still reports spaces inside emphasis delimiters but no longer provides
  automatic fixes, including editor fixes. Repair the reported emphasis manually;
  inserting escapes or removing whitespace can change literal Markdown meaning.

### Added

- `fmt --preflight` and `check --fix --preflight` validate and plan the complete
  selected file batch before applying any writes, with atomic replacement per
  file after successful planning.
- Configurable coverage policies with block diagnostics and invocation-wide
  fail-fast behavior. Invalid tool definitions receive central configuration
  warnings, made fatal by `--deny-config-warnings`.
- Fail-fast tool policies report an incomplete invocation (exit 2), including
  when document finding failures are disabled with `--fail-on never`.
- Shared full-table language recognition and flavor-aware fence coverage.
  No-tools invocation errors preserve JSON's findings array and use SARIF
  invocation notifications rather than assigning errors to a document.
- `--stdin-batch-targets FILE` supplies a NUL-delimited file/directory inventory
  for cross-file existence checks without requiring placeholder documents.
- **MD013**: add reflow-break-code-spans to keep code spans whole while emphasis wraps ([bd41ee8](https://github.com/rvben/rumdl/commit/bd41ee8fb9c3ddac017b6a62430c8dec396ed58c))
- **fmt**: add Bun code-block formatting and reduce redundant checks ([2605ead](https://github.com/rvben/rumdl/commit/2605ead28dbf75ff219af9404d1790c7efa3234e))
- **stdin**: accept separate batch link target inventories ([56c492b](https://github.com/rvben/rumdl/commit/56c492b541c1c78a212d01a11bce1d9983d45d4a))

### Fixed

- Headings inside blockquotes and list items are checked and fixed relative to
  their container. Heading spacing, indentation, capitalization, and reflow
  preserve list markers and avoid rewriting literal text or template code.
- Tables nested under multiple containers are recognized. Blank-line checks
  respect MkDocs admonition openers and Markdown-enabled HTML boundaries;
  HTML markers inside comments and indented code remain literal content.
- **MD035**: leave a first-line thematic break unchanged when fixing it would
  turn the following content into front matter.
- File discovery skips source-code files matched by broad include patterns,
  while explicitly supplied unsupported source files still receive an error.
- Windows path matching handles device-prefixed paths and directory separators
  consistently across discovery and per-file configuration.
- Reject invalid UTF-8 in external tool stdout instead of replacing invalid
  bytes and allowing that output to become formatted document content.
- **deps**: update rustls to address security advisories ([7acb91a](https://github.com/rvben/rumdl/commit/7acb91ad797bf792baad33de3eb356f017a8544e))
- **MD058**: follow the parser on whether a bare marker opens a list item, and limit the list tab check to table rows ([0075568](https://github.com/rvben/rumdl/commit/007556897ade7e6d23590b4f965ad90e4252b16d))
- **MD056**: confirm tables longer than the parser slice limit ([3e55b6c](https://github.com/rvben/rumdl/commit/3e55b6c4c4e4154fb543d82ddb9cec4147ed0b43))
- **MD058**: require a blank line before a table after a bare marker that opens no item ([2f259fd](https://github.com/rvben/rumdl/commit/2f259fde1f49cf62b10d0bb8a16937e8551828a4))
- **MD056**: leave text the parser does not read as a table alone ([f1cd37b](https://github.com/rvben/rumdl/commit/f1cd37b12dad1f1c8f5611d04eec4b6b4629c77f))
- **MD060**: confirm a MkDocs table that follows the container opener directly ([d3ef855](https://github.com/rvben/rumdl/commit/d3ef85532b95dbc90e2abd52bc69b8eb287c8935))
- **MD060**: keep the indentation of tables in admonitions and content tabs ([5d8b0f1](https://github.com/rvben/rumdl/commit/5d8b0f17218deb8838e8d0130a3f347fc7869c75))
- **MD056**: keep a table in a quoted list item and after a definition from being corrupted by fixes ([84be18d](https://github.com/rvben/rumdl/commit/84be18d765625e519004c1122e731ae0585d45d4))
- **MD060**: rewrite only tables the Markdown parser confirms ([b7bd275](https://github.com/rvben/rumdl/commit/b7bd275c02a37a92b0453cde5757b3d193a00c0f))
- **config**: find user config under ~/.config on Windows and explain discovery ([77e3c42](https://github.com/rvben/rumdl/commit/77e3c4237e1bae477157e9d09979ac9c5d29d77c))
- **inline-config**: accept directive comments without whitespace after the opener or before the closer ([56f02cb](https://github.com/rvben/rumdl/commit/56f02cb982bc7e7f7d337f3ebd8707e509c42f10))
- **MD077**: end the item at a tight line that does not continue its paragraph ([77b8840](https://github.com/rvben/rumdl/commit/77b88401566d9cae88e46cc6006a2aed08a6bda6))
- **MD065**: keep a fix from moving a rule out of its list item or turning a quoted heading into a rule ([18a4458](https://github.com/rvben/rumdl/commit/18a44581fcb4d12df2a820cab5b047b563d587d7))
- **MD027**: keep lazy blockquote lines indented four or more spaces from changing the parse ([25e98af](https://github.com/rvben/rumdl/commit/25e98af1dbd5e4ec217fa6b5c6e44c43f9602611))
- **MD003**: keep Unicode whitespace in ATX heading text ([6c49f9f](https://github.com/rvben/rumdl/commit/6c49f9f6806bc5876bc32d4c5d06a799ba941e56))
- **lsp**: read the level of a hovered heading from the parser ([4ebb586](https://github.com/rvben/rumdl/commit/4ebb586c79735ac3222083f412205e19028f8ca7))
- **MD026**: check and fix headings inside blockquotes and list items ([ceb994c](https://github.com/rvben/rumdl/commit/ceb994c466820ced58dc77388f0e2845aba4f394))
- **MD062**: keep blockquote markers and non-CommonMark spaces out of fixes ([60948d3](https://github.com/rvben/rumdl/commit/60948d3897f43a32a6f41d9befeda968eaed1158))
- **MD013**: keep reflow from moving text across a bare list marker ([9933ebd](https://github.com/rvben/rumdl/commit/9933ebde26001dc38bf35091badb2cf254dce69e))
- **lint_context**: accept only ASCII digits in an ordered list marker ([b1f1983](https://github.com/rvben/rumdl/commit/b1f1983cff9521c105df3f5e48f635f0e875c4bf))
- **lint_context**: read only spaces and tabs as the padding after a list marker ([dea556c](https://github.com/rvben/rumdl/commit/dea556c55f1dd036bb561336368e98b3dc084b49))
- **MD026**: keep the list marker when removing trailing punctuation from a heading on a marker line ([cab9c14](https://github.com/rvben/rumdl/commit/cab9c146837bb899ea1067d803ca3e114983780c))
- **lsp**: rename the text of a heading on a list marker line without touching its marker ([f8abc14](https://github.com/rvben/rumdl/commit/f8abc14d2dcff2d675a7ab63b9ad4494cc351660))
- **MD063**: keep the list marker when capitalizing a heading on a marker line ([54e66a2](https://github.com/rvben/rumdl/commit/54e66a27e11dce74007e88f4728dc654b4b2df32))
- **MD041**: treat a heading that opens a list item as list content, not a first-line heading ([b97b57a](https://github.com/rvben/rumdl/commit/b97b57a9bc1b65e8bc3b2c1ecd5cc429c6a477e1))
- **MD025**: keep the list marker when demoting an extra top-level heading ([292b80a](https://github.com/rvben/rumdl/commit/292b80a1393d2f5f3b0b8e6b0dd8c43af15f8949))
- **MD022**: do not add a blank line above a heading that opens its list item ([c0676d4](https://github.com/rvben/rumdl/commit/c0676d4ccb46dd30f2fc2db67addacaa6c288fd0))
- **MD021**: keep the list marker of a closed ATX heading on a marker line ([ec1b64e](https://github.com/rvben/rumdl/commit/ec1b64e04fd521b68504713c8c00e6d557935bf0))
- **MD019**: measure extra spaces after the hashes of a heading on a list marker line ([d996536](https://github.com/rvben/rumdl/commit/d996536d5a5e736df140b5ebf9f9f6271c2f651a))
- **MD003**: keep a marker-line heading in its list item when changing style ([0ac54b5](https://github.com/rvben/rumdl/commit/0ac54b5882338fa8838a176ae69da7c6a98068b9))
- **lint_context**: record headings that begin on a list marker line ([28aaf36](https://github.com/rvben/rumdl/commit/28aaf36113fc9c42eeb78981d3f0d60ae19c8080))
- **MD069**: leave thematic breaks and dependent lines alone and keep the first marker ([7881cbe](https://github.com/rvben/rumdl/commit/7881cbea882aec216948d8b73ba2a7e9d54ddd24))
- **MD077**: keep continuation content inside the list item that owns it ([f6ef2ab](https://github.com/rvben/rumdl/commit/f6ef2ab73daf430fbf80ea2bc8d11a85b6fd97f3))
- **MD031**: keep a fenced block in its list item and leave unclosed fences alone ([5902a03](https://github.com/rvben/rumdl/commit/5902a03b92bcfacdeeed1a8eadd14d5fb833b9cd))
- **MD010**: leave the text of an inline code span untouched ([7009810](https://github.com/rvben/rumdl/commit/70098108a9c909b6966b156970017a6f0d5b01f7))
- **MD009**: keep whitespace that ends a line inside a multi-line code span ([4859c8a](https://github.com/rvben/rumdl/commit/4859c8a51064b9279e61022e213338aac2a7fe69))
- **cli**: report a panic in one file as an error for that file instead of aborting the run ([b010c43](https://github.com/rvben/rumdl/commit/b010c43573282b62a36b02823894ce0856d51e57))
- **lint_context**: stop a setext heading ending in an attribute block from crashing the parser ([5e45599](https://github.com/rvben/rumdl/commit/5e45599177c4df9eae2532a0f529b864a938e23e))
- **MD010**: expand leading tabs to their CommonMark columns and drop trailing tabs ([0c33ce5](https://github.com/rvben/rumdl/commit/0c33ce5cc748e8e128a2106967b0f3fcd664ad1c))
- **lint_context**: read a marker or an ATX shape indented four columns as text ([5add655](https://github.com/rvben/rumdl/commit/5add6552f79c9b8a9cae4b5bb0a5df4b6371015f))
- **MD022**: keep a heading that begins a list item directly under its bare marker ([cd805cf](https://github.com/rvben/rumdl/commit/cd805cfb037f0675d9af40af1f8286956a24ed56))
- **MD023**: measure heading indentation from the list item's content column ([5bd6f5b](https://github.com/rvben/rumdl/commit/5bd6f5b95015b255782a38d419518adcf869c426))
- **MD003**: decline ATX to setext conversions that would change the document structure ([a9b552d](https://github.com/rvben/rumdl/commit/a9b552d036e30b8eff5a62bff73b322b0a869267))
- **lint_context**: treat a bare list marker as an empty list item, not setext heading text ([8168f65](https://github.com/rvben/rumdl/commit/8168f655e8f5073e2ba18ef364918df717812add))
- **MD013**: keep #word references off the start of reflowed lines ([e069f1e](https://github.com/rvben/rumdl/commit/e069f1e0d671edf700f748f4f4de3ad055348f72))
- **MD035**: do not rewrite a thematic break into a setext underline ([1c66de3](https://github.com/rvben/rumdl/commit/1c66de3f3bfccf74b8c55231cbe601098440937a))
- **config**: reject leading ! in exclude patterns instead of misreading them ([76e4b57](https://github.com/rvben/rumdl/commit/76e4b57971d8f8ae57147cb8a6a3f71525625f6f))
- **MD034**: do not report a scheme with no host as a bare URL ([95efa02](https://github.com/rvben/rumdl/commit/95efa0258502e02ea83689b3079436bf08cfcdb9))
- **MD051**: percent-decode link fragments before resolving them ([c3be202](https://github.com/rvben/rumdl/commit/c3be2021e5c02d7a743d459949dfdfabd5eb5463))
- **MD013**: join a single sentence wrapped inside a list item in sentence-per-line mode ([4348ab2](https://github.com/rvben/rumdl/commit/4348ab27d58430ead1968e1dfed1e53fc4965f67))
- **MD060**: preserve table continuations verbatim ([267ce68](https://github.com/rvben/rumdl/commit/267ce6843971f6fe2d6502f6a783b817be5ab378))
- **MD060**: preserve pipe-less table body content ([b59024c](https://github.com/rvben/rumdl/commit/b59024c748644f310e2af6818ebaa4c56131779d))
- **code-block-tools**: treat MkDocs syntax inside fenced blocks as code ([6182b96](https://github.com/rvben/rumdl/commit/6182b9656d19825626f57fef0027d0308441aede))
- **code-block-tools**: refuse formatted code that would end its block early ([d89051a](https://github.com/rvben/rumdl/commit/d89051a0b9a4e2c4906c8b79cc83aaa5cfb20c90))
- **code-block-tools**: lint embedded markdown inside blockquotes ([f82de52](https://github.com/rvben/rumdl/commit/f82de52378ab79a2fef5af7f4b9588be8eb807bb))
- **code-block-tools**: handle code blocks inside lists and blockquotes ([f7ddcd6](https://github.com/rvben/rumdl/commit/f7ddcd602c408895862a5d3ce88bb1dfa45220e1))
- **MD046**: ignore fence markers inside front matter ([044be22](https://github.com/rvben/rumdl/commit/044be22f821b85bf5d42e6f1adc285aea33e8a04))
- **MD046**: leave an indented block alone when its backtick line cannot open a fence ([1d784cc](https://github.com/rvben/rumdl/commit/1d784cc54a844e85f87024d7ac536233130cc0f9))
- **MD046**: dedent a misplaced fence only when its last line closes it ([ccc9b91](https://github.com/rvben/rumdl/commit/ccc9b91f5f9167a5695a954b850dc8c3972c41c9))
- **MD046**: keep the code text of whitespace-only lines when fencing ([5927307](https://github.com/rvben/rumdl/commit/59273075a915bcd099b6c95877135c36fb91f8d5))
- **MD046**: check indented code in files indented only with tabs ([2908694](https://github.com/rvben/rumdl/commit/29086944b1bb9af4a265b5d5e7e52813daf98d24))
- **MD046**: keep a misplaced fence in its container when dedenting it ([952c79f](https://github.com/rvben/rumdl/commit/952c79fced88a4e8db58db5c66c761d95924d5a2))
- **MD046**: fence indented code at its container's content column ([1da7b83](https://github.com/rvben/rumdl/commit/1da7b8312472f66154c3cd9bfaddffe3fee0a9c9))
- **MD046**: close a fence indented short of a list item's content column ([622c9cb](https://github.com/rvben/rumdl/commit/622c9cb857e03dd5db55e306ba19a165cd0e07f6))
- **MD056**: pad a short delimiter row with `---` ([807899c](https://github.com/rvben/rumdl/commit/807899cec5add50b20a9e84b30fed68f25f3a05c))
- **MD056**: keep extra table cells that contain text ([9b61072](https://github.com/rvben/rumdl/commit/9b6107236e2416ea2f510ed3ca24bf48b0ef041a))
- **config**: recognize the MD060 table-column-style alias ([4c101e7](https://github.com/rvben/rumdl/commit/4c101e78ecfffbfc57866ddeba349d67fd8621e7))
- **config**: honor CLI2 ignores across CLI and LSP ([c562eb3](https://github.com/rvben/rumdl/commit/c562eb3691381420500b95ba6a073ae34a4b984d))
- **config**: resolve markdownlint-cli2 configs like markdownlint-cli2 ([0256df7](https://github.com/rvben/rumdl/commit/0256df7cd88e9d5fb2eff4734c7ce20e6ece7b78))
- **code-block-tools**: support home discovery without native features ([cdf4dd3](https://github.com/rvben/rumdl/commit/cdf4dd3adf1928a1c2e6040aea650e8273f9534e))
- **code-block-tools**: use reliable native stdin format checks ([d8c5be5](https://github.com/rvben/rumdl/commit/d8c5be522f4f8dac8ef8f20ff2b324889e6a8fd4))
- **MD046**: fence the whole indented block when a line looks like a list, quote or footnote ([4b07d7e](https://github.com/rvben/rumdl/commit/4b07d7ef9481316676deed1a0dbd1fb03527da1d))

### Breaking Changes

- **MD037**: stop offering unsafe emphasis fixes ([cfdd1bf](https://github.com/rvben/rumdl/commit/cfdd1bfff105003d606b8d7c63bd1d46772596b5))

### Performance

- **links**: reuse document destinations and anchor facts ([e55b474](https://github.com/rvben/rumdl/commit/e55b474398c7ac0b4bf694af38846ca1c8b39569))
- **input**: reuse conflict scans and avoid LF allocations ([01abef9](https://github.com/rvben/rumdl/commit/01abef9c8a2b28070f83a0d95742d2368a97a83c))
- **context**: share block analysis and skip absent structures ([aa93bd9](https://github.com/rvben/rumdl/commit/aa93bd96b1d28381dfb741dccc1a88e142532412))
- **rules**: reuse parsed facts and discovered source identities ([b14cafe](https://github.com/rvben/rumdl/commit/b14cafec01c33f02650e0939832222d78c04ebf4))
- **context**: share source scans and reuse temporary buffers ([b85e7a4](https://github.com/rvben/rumdl/commit/b85e7a4212e1b9d29290cad84088e7da1d5ec08f))
- **fmt**: reuse stable analysis and avoid redundant scans ([9046164](https://github.com/rvben/rumdl/commit/904616421ddbbd5cdc66fd3fe5b217b146d71e1f))
- **fix**: reuse dependency graphs and selected rule order ([b4f4d53](https://github.com/rvben/rumdl/commit/b4f4d535d9345c89223cd108023f59fe26b0a1f6))
- **parser**: skip marker regexes for ordinary text ([8bec725](https://github.com/rvben/rumdl/commit/8bec72538dbf3684c481bcc24eb96858e3f85329))
- **fmt**: reuse initial analysis and directory snapshots ([d4a66ea](https://github.com/rvben/rumdl/commit/d4a66ea093234064e3e6f1bd666e3b56a2b52107))
- **parser**: share Markdown analysis and add native source scanning ([694364a](https://github.com/rvben/rumdl/commit/694364a8bbb7c0b3bc628223a3d9b51ede2e96c8))
- **fmt**: reuse lint context while wrapping fix rules ([0efc07d](https://github.com/rvben/rumdl/commit/0efc07ddb8ebb621c157db8d118b04aa50b93c82))
- skip document reconfiguration parsing without overrides ([78621a4](https://github.com/rvben/rumdl/commit/78621a4904427a5ee67423e6ae9459d95998c66d))

## [0.2.79](https://github.com/rvben/rumdl/compare/v0.2.78...v0.2.79) - 2026-10-09

### Added

- **MD095**: detect confusable link destinations with accurate source spans ([7937059](https://github.com/rvben/rumdl/commit/79370591b0f474712f66c0d7fed020de198cc0a1))
- **MD060**: add stable configurable table-cell padding ([b2323fd](https://github.com/rvben/rumdl/commit/b2323fd8443f8459cb0b4c32e87a357ca47b3c0c))
- **MD013**: add opt-in sentence-pack reflow (#915) ([d736ced](https://github.com/rvben/rumdl/commit/d736ced0897e08ab83f40697bcfbcf500d67fc4e))
- **code-block-tools**: add format-mode = "pipeline" to chain formatters ([b1da3de](https://github.com/rvben/rumdl/commit/b1da3dedcbe21c6ecfc9d660e3c0d247183cd30a))
- **docs**: add question search and aggregate usage tracking ([aaabeaa](https://github.com/rvben/rumdl/commit/aaabeaa3103fd79a1238160753e01f1b16ca7a63))

### Fixed

- **MD013**: count only rewritten prose in list sentence warnings ([276f266](https://github.com/rvben/rumdl/commit/276f266c46ab12024e95faec93cbc240515bb1f6))
- **MD013**: preserve reflow structure and expand scheduled fuzz coverage ([73a9731](https://github.com/rvben/rumdl/commit/73a973114efaae713d43885ab26911377cc4847a))
- **MD013**: preserve source sentence breaks and emphasis step labels ([042d304](https://github.com/rvben/rumdl/commit/042d304c43984520cac92b1c075bf2bcc261152e))
- **MD013**: keep emphasized step labels within their sentence ([c1d1073](https://github.com/rvben/rumdl/commit/c1d1073488f80d501a4accf41800cc35f044a7a4))
- **MD013**: keep a deep continuation line from setting a list item's indent ([fc8cacd](https://github.com/rvben/rumdl/commit/fc8cacdfb067281a253bfacf40f2b2ab447674aa))
- **MD013**: preserve document structure during reflow ([79e8b95](https://github.com/rvben/rumdl/commit/79e8b95354679396be264e6834fa26c6b52efe66))
- preserve Markdown content across lint fixes ([37dc5e7](https://github.com/rvben/rumdl/commit/37dc5e72585270756183653e2a83912910945059))
- **MD013**: read the code spans of a paragraph whose first line is indented ([4879938](https://github.com/rvben/rumdl/commit/4879938cc19b942cd9eddc9076087c8ae60174c5))
- **MD013**: keep a code span whole where only a reader without math sees it ([7f22aa9](https://github.com/rvben/rumdl/commit/7f22aa94c3a9495ba1dfd0cb1f3105a1e47d2525))
- **MD013**: keep a footnote's hard breaks and the lines its paragraph runs on into ([224509d](https://github.com/rvben/rumdl/commit/224509d1b90e5a2dadb2476b72f5a59102f58609))
- **MD013**: keep a quoted item's marker where a later line sits short of its content ([84309ba](https://github.com/rvben/rumdl/commit/84309bae6c440df73a44bca5c73e22bd39d77860))
- **MD013**: recognize `)` ordered list markers ([2c9cced](https://github.com/rvben/rumdl/commit/2c9cced2e6bc8f961f9e4ee0f3acd930ceaaaf32))
- **MD013**: leave a paragraph as written where a code span runs into indentation ([66a0855](https://github.com/rvben/rumdl/commit/66a0855c95a2e6ecb738562e745d15f557dd1f85))
- **MD013**: keep a code span whole across a line that looks like a block start ([efc637d](https://github.com/rvben/rumdl/commit/efc637da22c52f6962e22f9b87b71d18bce8484f))
- **MD013**: keep a heading inside a list item on its own line ([fbe3671](https://github.com/rvben/rumdl/commit/fbe3671c55e664f4fe13f85d7dd629ea66b0eb07))
- **MD013**: keep the indentation of HTML text in a list item ([dd1dbf5](https://github.com/rvben/rumdl/commit/dd1dbf56aa0e86c52c411b0c6343224dae6b4964))
- **MD013**: run an HTML block on past its closing tag to a blank line ([cfc5840](https://github.com/rvben/rumdl/commit/cfc5840965b5c34ebd3d29800b1d344e6a315b2c))
- **lint_context**: run an HTML block opened by a closing tag to a blank line ([f1d4b66](https://github.com/rvben/rumdl/commit/f1d4b6665cab3c104eea50fa1a0d8983b1edacd4))
- **MD013**: keep a line after a lone task checkbox out of the item ([bf1712c](https://github.com/rvben/rumdl/commit/bf1712cab2a3ce435c8f9f67380381697ee91808))
- **lint_context**: run an HTML block closed on its opening line to a blank line ([28f5927](https://github.com/rvben/rumdl/commit/28f5927454d09c693b5ff1ef4b5a34320a57c97d))
- **MD013**: keep an item paragraph's indentation over a lazy line ([2065813](https://github.com/rvben/rumdl/commit/20658135da6a1e8481056d015a2f02e893d8581c))
- **MD013**: end a list item at a line after its HTML block ([0b1694b](https://github.com/rvben/rumdl/commit/0b1694ba3783b61c892a7e2d344a7a1ba7e42ca5))
- **MD013**: strip enclosing item indentation from a lazy line in a code span ([2926426](https://github.com/rvben/rumdl/commit/292642606b631d108cc6c5fda842e575df5ef6f9))
- **MD013**: never start a wrapped line with a table delimiter row ([071a070](https://github.com/rvben/rumdl/commit/071a070acd62c443003fa6a29d0d25c8650cbbab))
- **MD013**: drop extra marker padding before an item line kept as written ([4a1aae9](https://github.com/rvben/rumdl/commit/4a1aae9e1ac679bcf32dfc0738f67c2c6e40d4e7))
- **MD013**: keep a link reference definition that opens a list item paragraph ([d579c9b](https://github.com/rvben/rumdl/commit/d579c9b00ba103d8400299577612688a2be9f36e))
- **MD013**: reflow a lazy continuation line with its list item ([f55ebb2](https://github.com/rvben/rumdl/commit/f55ebb263c8f17182581cea44a024cd5f52e5378))
- **MD013**: keep a list item's marker spacing when reflow leaves lines it owns ([236d7b7](https://github.com/rvben/rumdl/commit/236d7b777af01175593f8a97e5fef6e75e06c802))
- **MD013**: keep a wrapped inline tag from opening an HTML block ([0d0b3e8](https://github.com/rvben/rumdl/commit/0d0b3e84c1cd36000a1c8ca3af67006fcc0f7c1b))
- **MD013**: keep code span whitespace across container line breaks ([2de3893](https://github.com/rvben/rumdl/commit/2de3893e2822850cf62247d934c2ef2aa4612658))
- **MD013**: split CJK sentences only where the line break renders as the gap ([8c21758](https://github.com/rvben/rumdl/commit/8c217581facdda30623b900940496321cdfff1f7))
- **parser**: continue a GFM table until a blank line or another block ([803e69c](https://github.com/rvben/rumdl/commit/803e69c1588e666e3509e4960c9e2673a962e12a))
- **MD056**: close a padded row that had no closing pipe ([4064ec6](https://github.com/rvben/rumdl/commit/4064ec6f545a42eeb0bec61d37cb47a86ecfb378))
- **parser**: recognize every CommonMark type-6 tag as an HTML block start ([937186a](https://github.com/rvben/rumdl/commit/937186afef2c7da09d20b5d727d7329518767d1f))
- **MD013**: keep a list item's paragraph and the HTML block after it tight ([98b1aa4](https://github.com/rvben/rumdl/commit/98b1aa4aee44f9e2b386201ccc750b08a8ff68cd))
- **MD013**: stop reflow ending a wrapped line in a literal backslash ([48ddcb9](https://github.com/rvben/rumdl/commit/48ddcb9c51381313aa3e34f1ec825d9a6ce6247c))
- **MD013**: stop reflow splitting a list item paragraph at a NOTE: line ([2b6120b](https://github.com/rvben/rumdl/commit/2b6120bc25caab35254de7349e08ce80c7963aca))
- **MD013**: drop a continuation line's indentation when reflow joins it ([5b1666d](https://github.com/rvben/rumdl/commit/5b1666df6dd4e29407a991193fcc366df48bf79b))
- **MD013**: stop splitting a sentence before clause punctuation after a CJK ender ([e9d055d](https://github.com/rvben/rumdl/commit/e9d055dde335a6a254c355ad5a80b48532a9f521))
- **MD013**: keep an element glued to sentence punctuation on its sentence ([8607da9](https://github.com/rvben/rumdl/commit/8607da96a85ce5fad712bf0b8eb3602b163b2fe4))
- **MD013**: stop reflow breaking inside inline HTML comments ([e0d00da](https://github.com/rvben/rumdl/commit/e0d00da7cbb056e6dfcf5cf489840850f6dacbb1))
- **parser**: read a markdown attribute inside fenced code as code ([e388d58](https://github.com/rvben/rumdl/commit/e388d58a87bc180047c8544fb2b25a0885ea972e))
- **MD013**: keep whitespace that CommonMark treats as content when reflowing ([a77a051](https://github.com/rvben/rumdl/commit/a77a051478b5b1ffc66fea831dac78dd4b901672))
- **MD013**: stop reflow joining a paragraph onto an empty list item ([9b54483](https://github.com/rvben/rumdl/commit/9b5448362c9c7079d36e01245def07bff6fb53e7))
- **config**: apply subdirectory configs in a repository without a root config ([634284e](https://github.com/rvben/rumdl/commit/634284e9fcc1bbe1f52f17d72f5ec9f4efc2ffcb))
- lint piped text under the nearest config of its --stdin-filename ([6605753](https://github.com/rvben/rumdl/commit/6605753e1df2d44d90550ca6372f417c633130d0))
- address CRLF bytes in --stdin-batch JSON fix ranges ([792bdbe](https://github.com/rvben/rumdl/commit/792bdbee693d8bbe313b0fda2e9264f8c5ebe2de))
- read Rust doc comments only on lines that start in code ([56e73e7](https://github.com/rvben/rumdl/commit/56e73e7829ddb555ddc075b0bea332891604d446))
- lint a Rust document in --stdin-batch through its doc comments ([3d17db3](https://github.com/rvben/rumdl/commit/3d17db394236cfd594f220399e4d4969986c6db7))
- refuse source-code files instead of linting them as Markdown ([49c6527](https://github.com/rvben/rumdl/commit/49c65271d4e523080a2f9d5766fcf7ef067c2fe8))

### Performance

- **MD035**: filter horizontal rule candidates before source checks ([c7e4242](https://github.com/rvben/rumdl/commit/c7e424280c327ef2935cf704fa3bb0e1e9520e1d))

## [0.2.78](https://github.com/rvben/rumdl/compare/v0.2.77...v0.2.78) - 2026-09-29

### Added

- **MD013**: add cjk-soft-break option to join CJK line breaks without a space ([5b5a744](https://github.com/rvben/rumdl/commit/5b5a744bde58eb821196b2a0908f5e2bf3c12b86))
- **MD013**: reflow definition list definitions ([f07ddc8](https://github.com/rvben/rumdl/commit/f07ddc8230871b361dc2dead1719f7c25a7ca610))

### Fixed

- **MD013**: keep CJK sentences on separate lines in semantic-line-breaks mode ([ea2798d](https://github.com/rvben/rumdl/commit/ea2798d9c91669aee55ba9dda3a2b3b7e488f26d))
- **MD013**: join soft breaks in MkDocs admonitions and tabs with one space ([962f1ee](https://github.com/rvben/rumdl/commit/962f1eeea569f9d2db060d69e2a6ab4782128b08))
- **code-block-tools**: invalidate cached results when a lint tool changes ([5ff393b](https://github.com/rvben/rumdl/commit/5ff393b24b4b11dee58c78ac9b19c8cb32bc6580))
- **code-block-tools**: treat empty formatter output as a tool failure ([8e1a0e7](https://github.com/rvben/rumdl/commit/8e1a0e7ec624a930e0b94ea710e5397750a718c2))
- **code-block-tools**: report lint tool failures at their block and honor on-error in check ([9f3ea71](https://github.com/rvben/rumdl/commit/9f3ea7165274207032a1b0fed2c14616fc767d2c))
- **playground**: build the playground engine from the repository at deploy time ([e342590](https://github.com/rvben/rumdl/commit/e342590f2494cf12e6e79b736d0807ae054ecdf6))
- keep each line's ending when fixing a file with mixed line endings ([6491db8](https://github.com/rvben/rumdl/commit/6491db8edce7c04b9426a58673d148ca394ced01))
- **lsp**: apply every content change in a didChange notification ([499d132](https://github.com/rvben/rumdl/commit/499d13213e564ac889cf6d2a700db526e1c5b949))
- **output**: map rule severity onto GitLab Code Quality severity ([9e795b9](https://github.com/rvben/rumdl/commit/9e795b9922ac99b648d8d2d87005582d7a1295a3))
- **MD032**: withhold blank lines that would change how the lists parse ([0db96d9](https://github.com/rvben/rumdl/commit/0db96d9198a0637153dee45c53f63b56f2c33cce))
- **MD032**: keep the blank line after a quoted list inside the quote ([f5b594d](https://github.com/rvben/rumdl/commit/f5b594d4c3c9f64cb7a21560c58df81baadde7f7))
- **MD032**: keep a split list's continuation lines before the blank line ([910f6fb](https://github.com/rvben/rumdl/commit/910f6fbfbbe9366a2a3f22824b3568704cc0742e))
- **lists**: read an over-indented backtick line as paragraph text ([9818039](https://github.com/rvben/rumdl/commit/9818039539875273aed633b092841131a15a58e3))
- **MD005**: judge a list after a blockquoted list on its own ([d6b5fee](https://github.com/rvben/rumdl/commit/d6b5fee19bc9d1a46e02ba2c791fee6c40a0e6d1))
- **MD046**: fence code after a quoted list at the document margin ([58f9e4f](https://github.com/rvben/rumdl/commit/58f9e4f80b4836f9d0f182f96d728d7cf6bbbe81))
- **MD077**: move a fenced block as a whole when it follows indented code ([d6b6e92](https://github.com/rvben/rumdl/commit/d6b6e924e43a4b8f3d1e1de42052697308ca9b33))
- **MD077**: end an item at a marker left of its content column ([5172347](https://github.com/rvben/rumdl/commit/5172347bb9a4698100508fdff2bb6877647c85f3))
- **reflow**: keep blank lines at the end of text passed to reflow_markdown ([ae72579](https://github.com/rvben/rumdl/commit/ae72579e112b09febf0e2137b67a5c92a923ac11))
- **code-block-tools**: keep trailing blank lines when formatting embedded markdown ([e2bb275](https://github.com/rvben/rumdl/commit/e2bb275d1dbbd197288f822bdc0e28dd1a642163))
- **lsp**: keep trailing blank lines when trimming trailing whitespace ([c5b6b35](https://github.com/rvben/rumdl/commit/c5b6b358dbb8ae9a06548b1d5c2a9f1672cc500c))
- keep a file's trailing blank lines when MD018, MD020, MD022 or MD071 fix it ([fe006a5](https://github.com/rvben/rumdl/commit/fe006a5c01b2d97ad8bb64cd36cbccd6455c9014))
- **MD077**: end an item at a blockquote opened left of its content ([801195a](https://github.com/rvben/rumdl/commit/801195aa390496ea0dbb347fd6a0480113060e5e))
- **MD077**: leave fence-like text in indented code blocks alone ([f11b6e6](https://github.com/rvben/rumdl/commit/f11b6e672112dc00e5210eb884abd3630b3cb798))
- **lists**: keep list fixes from changing the parsed structure ([fd94de0](https://github.com/rvben/rumdl/commit/fd94de0f5c6369a8ec5cdbbf906d017bfd480107))
- **lsp**: complete fence languages inside blockquotes and list items ([7ff9a2a](https://github.com/rvben/rumdl/commit/7ff9a2a2c7169789cd8be004534eefa28ac21eb3))
- **lsp**: render hover previews of markdown targets faithfully ([4ccac59](https://github.com/rvben/rumdl/commit/4ccac59ddf666e593bc347ca32b27c931cef4f6c))
- **lsp**: limit range formatting to the lines in the range ([b12e1fc](https://github.com/rvben/rumdl/commit/b12e1fc828159631bdb7b904da7dcee919c6a996))
- **lsp**: keep hard line breaks when trimming trailing whitespace ([4edfb17](https://github.com/rvben/rumdl/commit/4edfb17e3874d800327a398ac1ef012a86289b87))
- **lsp**: match requested code action kinds by whole segment ([f609907](https://github.com/rvben/rumdl/commit/f60990742fce509057c9588135f3ac3e0a42ef30))
- **lsp**: position references by character after multibyte text ([8d579b1](https://github.com/rvben/rumdl/commit/8d579b152c40e691a3c66d7f9fb9e28493ee505e))
- **lsp**: percent-encode file paths inserted by link completion ([df1eef6](https://github.com/rvben/rumdl/commit/df1eef6e669f88614d29209c581a5c74425c1f8c))
- **lsp**: resolve percent-encoded link destinations in navigation ([2b81128](https://github.com/rvben/rumdl/commit/2b81128b9d2d404c606ad18980db245e68e1439a))
- **lsp**: reindex a document from disk when it closes unsaved ([2672986](https://github.com/rvben/rumdl/commit/2672986fdb54b8308dfe39f5b3c19ae7d55d6157))
- **lsp**: apply configuration changes that set a flag back to its default ([24b557d](https://github.com/rvben/rumdl/commit/24b557d585271645904e16defe171d3750385a70))
- **output**: write JSON fix replacements with the file's line ending ([baf7d8e](https://github.com/rvben/rumdl/commit/baf7d8e2835c69e48c573d9590d6fd19c5e2e8ed))
- **MD046**: attach each block's conversion to its style warning ([d7b78e0](https://github.com/rvben/rumdl/commit/d7b78e07501f865c9b466c5c497349379a0c50c7))
- **lint_context**: recognize HTML blocks opened by any complete tag ([3e27b59](https://github.com/rvben/rumdl/commit/3e27b598f94c3dfde8be5795d761ebdbd5452d0d))
- **lint_context**: read a `>` line inside an HTML block as HTML text ([4bd0b65](https://github.com/rvben/rumdl/commit/4bd0b656a2855fc7465148ba3287028a76e9bc3f))
- **MD064**: skip spaces inside inline HTML comments and tags ([1f393f8](https://github.com/rvben/rumdl/commit/1f393f8d02d4debf4b0faef186c49e463f0ea85a))
- **MD049**: skip emphasis markers inside HTML blocks ([8921857](https://github.com/rvben/rumdl/commit/8921857ab5b13397f0519b8ef6a8b6f5f944fff7))
- **lists**: keep a parent's content out of a shifted or renumbered child item ([180ae66](https://github.com/rvben/rumdl/commit/180ae66b54875a9accd3ca6400ef379746511f54))
- **cli**: use the singular noun for a count of one ([13bfd48](https://github.com/rvben/rumdl/commit/13bfd4810a1bd6693107812fbaf899d6452286ac))
- **cli**: keep the --config help examples on separate lines ([9bc2752](https://github.com/rvben/rumdl/commit/9bc275253ebf84cf53046b85177044fe09d925f1))
- **config**: align provenance labels per section by display width ([5bf42a2](https://github.com/rvben/rumdl/commit/5bf42a2742fb72cee16ec25d48c4088898aa3798))
- **MD010**: report the tab column after multi-byte characters ([0c8698c](https://github.com/rvben/rumdl/commit/0c8698ca0e5220a88d3ee5d94e152aeb37b4f261))
- **cli**: honor --color and NO_COLOR in warning labels ([43e7518](https://github.com/rvben/rumdl/commit/43e75180afa160dc2c69a046b3563e7d46f76fac))
- **init**: never install the editor extension without a terminal ([a9c97f7](https://github.com/rvben/rumdl/commit/a9c97f7bd998bdc2a5457c9af976b435616634ba))
- **playground**: say when pasted or opened CRLF text is shown as LF ([d825f12](https://github.com/rvben/rumdl/commit/d825f122ee00681255372ded9d764af1a7f77a47))
- **playground**: count characters as code points, not UTF-16 units ([bb9f7de](https://github.com/rvben/rumdl/commit/bb9f7deee7b5b9ba763f57f1b035bb35fe920319))
- **playground**: let Retry reload the engine after a failed load ([33d9fc1](https://github.com/rvben/rumdl/commit/33d9fc166150b1a6ad1566d1537eebc2030bbab6))
- **wasm**: reject an unknown flavor instead of linting as standard ([7aac766](https://github.com/rvben/rumdl/commit/7aac7669017722870389704388c65d97ccde77ff))
- **MD077**: leave paragraph text that would open a block where it is ([f11438e](https://github.com/rvben/rumdl/commit/f11438ea6a1a254394dd59dba33a889f63f3eb89))
- **MD077**: keep a nested item open across a lazy continuation line ([b071275](https://github.com/rvben/rumdl/commit/b0712756d18bb5d7c766a221f6f11785d3b0cca3))
- **MD034**: keep trailing emphasis delimiters and colons out of the autolink ([187d50b](https://github.com/rvben/rumdl/commit/187d50bb043c75daa931b1073a1dc3d6ae226791))
- move a list item's owned lines when a fix moves its content column ([7f4c41e](https://github.com/rvben/rumdl/commit/7f4c41ece6978f9bfb904fbb5818deff5e922d9d))
- **lint**: apply inline config and severity overrides in Rust doc comments ([2e805b2](https://github.com/rvben/rumdl/commit/2e805b244f058bc2b0c411965e27242ed493928a))
- **MD051**: check cross-file fragments in the file MD057 resolves ([a0c869d](https://github.com/rvben/rumdl/commit/a0c869d6bc3848611744a8822d0028f6b2265c6a))
- **MD057**: resolve links to directories implied by a stdin batch ([9b63e4e](https://github.com/rvben/rumdl/commit/9b63e4e81c0ec31d48c1bf1334eeb3d6e7a9a6d2))

### Performance

- **code-block-tools**: find code block line numbers with a line index ([96e77db](https://github.com/rvben/rumdl/commit/96e77db9f12c6ade83bab33b5521216203a4e620))
- **code-block-tools**: wait for tool exit on a process handle instead of polling ([e12c3f9](https://github.com/rvben/rumdl/commit/e12c3f93eb464006cf1adb0a5ea6577086526bef))
- **config**: read the working directory only for files outside the project root ([1274cff](https://github.com/rvben/rumdl/commit/1274cff3b05c070e53067f7919ba253e063bd21a))
- read the working directory once when relativizing reported paths ([eeb31dc](https://github.com/rvben/rumdl/commit/eeb31dccac772ee69d437bc01cc9ce536e0f608b))
- resolve each file path once, at discovery ([a15a5b7](https://github.com/rvben/rumdl/commit/a15a5b7118c5147fe026c74c01c0472b3b129406))
- **MD032**: look up list membership per line instead of scanning every list ([fff9a47](https://github.com/rvben/rumdl/commit/fff9a475920c975b9a62f5f80c55deb343632692))
- **fix**: apply warning fixes in one pass instead of shifting the buffer per edit ([6668f12](https://github.com/rvben/rumdl/commit/6668f12239cb47e682f3843b7dafde96750ad98e))
- **playground**: render problems in pages and keep the list while checking ([a7111e6](https://github.com/rvben/rumdl/commit/a7111e6fd4f0fe63d4f968b4c1f11e6b74db72c2))
- **fix-coordinator**: carry on after a fix instead of restarting from the first rule ([6068edb](https://github.com/rvben/rumdl/commit/6068edbef47b5e354970f25de7be736d0a2c26b8))
- **MD057**: resolve the document's directory for a cache fingerprint only when needed ([21540f1](https://github.com/rvben/rumdl/commit/21540f19467f052e6e6fbbe34a914c5279f4b164))
- **MD057**: resolve a document's directory only when a link needs it ([092d019](https://github.com/rvben/rumdl/commit/092d0195d5b2d2737904f1c723433a09608dd892))
- **MD033**: index closing tags once instead of searching per opening tag ([1c25b74](https://github.com/rvben/rumdl/commit/1c25b74e164b24fca6c607fc5d481dbb3562239c))
- **MD005**: stop rescanning earlier siblings for every list item ([4cafb1d](https://github.com/rvben/rumdl/commit/4cafb1d250c2f39f359f7a6668bfc63923977fd0))

## [0.2.77](https://github.com/rvben/rumdl/compare/v0.2.76...v0.2.77) - 2026-09-23

### Fixed

- **release**: never replace published GitHub Release assets ([471d97e](https://github.com/rvben/rumdl/commit/471d97ee93aaf8e71e116213731157aebb5e0ec1))

### Performance

- **release**: cut published wheel size 6% with fat LTO ([7605780](https://github.com/rvben/rumdl/commit/7605780a4c45aecf83d1d12e399edc1fd7dccc58))

## [0.2.76](https://github.com/rvben/rumdl/compare/v0.2.75...v0.2.76) - 2026-09-23

### Added

- **MD094**: report each invalid UTF-8 sequence, with its position ([6c25d76](https://github.com/rvben/rumdl/commit/6c25d76c5df831f1c1c7673b9914bfaea2b623f1))
- **encoding**: lint files containing invalid UTF-8 instead of skipping them ([f531bf4](https://github.com/rvben/rumdl/commit/f531bf4c9207216e6fa770602ae36899c8ec5f82))

### Fixed

- **MD013**: leave definition lists as written when reflowing, instead of moving a definition's later paragraph out of the list ([93ab135](https://github.com/rvben/rumdl/commit/93ab1356b1c0bb65643b8648215c90eefd3d3e5e))
- **MD013**: keep every block of consecutive mkdocstrings blocks out of reflow ([7199b0a](https://github.com/rvben/rumdl/commit/7199b0a4c6a6c0699a8c0ae7d575644520f91338))
- **MD013**: recognize mkdocstrings blocks whose identifier has no dot ([31b56ea](https://github.com/rvben/rumdl/commit/31b56eaa7e0010a9e2244b5e91b579593c84520b))
- **cli**: report a skipped file on the same stream as the run's other findings, not always stderr ([9558bc5](https://github.com/rvben/rumdl/commit/9558bc5ffb7970b13b2713521ce643a5d01dc09a))
- **MD092**: follow the invocation's rule selection ([b0dfbe2](https://github.com/rvben/rumdl/commit/b0dfbe235aa0002a961656b235c583b5bfc3cea7))
- **lint-context**: record only CommonMark headings as headings ([1479a1e](https://github.com/rvben/rumdl/commit/1479a1e0369490a17899318fa3dac460928ba0d7))
- **cli**: name every ignore file --respect-gitignore controls ([268a54d](https://github.com/rvben/rumdl/commit/268a54d9afcd3eb9cec2a80276600221a93f15ce))
- **discovery**: attribute empty runs to .markdownlintignore separately ([834e10c](https://github.com/rvben/rumdl/commit/834e10cf53846d4647ebdb6805f2b2791d1f0dd7))

## [0.2.75](https://github.com/rvben/rumdl/compare/v0.2.74...v0.2.75) - 2026-09-20

### Added

- **md093**: add opt-in rule for inline formatting in headings ([ed627ef](https://github.com/rvben/rumdl/commit/ed627ef25d2040e309fe4e28833d935c8834f681))

### Fixed

- **md013**: add opt-in link text wrapping ([effdb6a](https://github.com/rvben/rumdl/commit/effdb6a7ba0d9fc3cfa52cf17eefc62282026ddc))
- **MD013**: protect opt-in bracket display math during reflow ([e2c7fe8](https://github.com/rvben/rumdl/commit/e2c7fe87965f16c9d77e029d5d086f4e0f069a45))
- **MD044**: add opt-in whole-word matching for identifiers ([013621e](https://github.com/rvben/rumdl/commit/013621e8d469f16dd05d63610f3e76db1545b012))

## [0.2.74](https://github.com/rvben/rumdl/compare/v0.2.73...v0.2.74) - 2026-09-18

### Added

- **code-block-tools**: add explicit rumdl, oxfmt, djlint, and shuck modes ([77f0e55](https://github.com/rvben/rumdl/commit/77f0e55f1d5d53ad65f0fd6f4688a09f9a82bf7d))

### Fixed

- **MD092**: allow scoped suppression of documented conflicts ([6f9a6cb](https://github.com/rvben/rumdl/commit/6f9a6cb082005415a23a979d8e3c59f7f745e80e))
- **MD032**: keep parent list items open after nested lists ([952c507](https://github.com/rvben/rumdl/commit/952c50795102d85b0dc3350eada02983cce94152))
- **MD026**: delete a setext heading's trailing punctuation where it stands ([7f0981c](https://github.com/rvben/rumdl/commit/7f0981c9b3ea85634e932124a5b9b7203d519cba))
- **parser**: keep link reference definitions out of a setext heading ([80fdfc3](https://github.com/rvben/rumdl/commit/80fdfc37425bd8a9d98c7dbd7ca7f61a92d4e2bb))
- **parser**: read the whole paragraph as a setext heading ([5d7b046](https://github.com/rvben/rumdl/commit/5d7b046008d5c02fb983822637689b43a66db02d))
- **parser**: lint the headings a short or quoted setext underline makes ([e183924](https://github.com/rvben/rumdl/commit/e1839244bd9a996f06c66e01610941a96b01e445))
- **parser**: keep a container open below a block written inside it ([e2c13b7](https://github.com/rvben/rumdl/commit/e2c13b7dd1655e4d2d736a057aa53d0b1b26736d))
- **parser**: read an empty list item under a paragraph as its text ([68a04ae](https://github.com/rvben/rumdl/commit/68a04ae928f12360fefac3926c119fdff17e1ddb))
- **MD013**: write one space at a soft break after a trailing space ([6388794](https://github.com/rvben/rumdl/commit/6388794c27ee7ee35eece5dcddadf13e277829db))
- **MD013**: keep a whole-line display math expression on its own line ([cc518ab](https://github.com/rvben/rumdl/commit/cc518ab335e6efa863b8730e6712462c97fe9ca6))
- **MD013**: read no math span through a code span ([f069246](https://github.com/rvben/rumdl/commit/f0692465b1dd4bc7bc1ea7bba67dd197e0d9b2bd))
- **MD013**: keep a definition-list marker written on its own line ([7e11b9e](https://github.com/rvben/rumdl/commit/7e11b9e492f5a257d42edddb97ba85c0e3dcdba5))
- **MD013**: split a CJK sentence only where its delimiter runs pair ([06ba814](https://github.com/rvben/rumdl/commit/06ba814fd11e928184a2e509fbec662057faf729))
- **MD013**: keep a closing bracket with the CJK sentence it ends ([a2a82de](https://github.com/rvben/rumdl/commit/a2a82de4185d203787516b27f7cc1db6f3232252))
- **MD057**: require the link target's exact case on case-insensitive filesystems ([202da50](https://github.com/rvben/rumdl/commit/202da50c8a63751b10225ef23550369ae62035e1))
- **MD057**: check inline links whose text wraps onto another line ([943d1de](https://github.com/rvben/rumdl/commit/943d1de9367ef6fdc2597508f4ad14fdf276d7db))
- **parser**: read a link label to the bracket the inline parse closes it at ([8ace221](https://github.com/rvben/rumdl/commit/8ace22171eaed18ef4c752db9411d418e0fc9679))
- **parser**: read no setext heading inside an HTML block ([9eebbd3](https://github.com/rvben/rumdl/commit/9eebbd327a98e5b4e1da273af585448aa7fb4810))
- **parser**: end a paragraph at an MDX flow expression ([8f2def2](https://github.com/rvben/rumdl/commit/8f2def2c8cec75cddd3e10205ef3f51247a05125))
- **MD090**: report a break under the underline of an equals setext heading ([b78d5eb](https://github.com/rvben/rumdl/commit/b78d5eb1067434a0fc180481b2629afbc3e51988))
- **MD065**: keep the underline of a quoted setext heading ([320b7d0](https://github.com/rvben/rumdl/commit/320b7d0616caca9103e8cb6f291c4666ade38196))
- **parser**: detect setext headings that start with markup or sit in a blockquote ([5513bb8](https://github.com/rvben/rumdl/commit/5513bb8ec54b4884b1595e6b625f8dda8b52c362))
- **lsp**: apply only the fixes rumdl fmt applies in Fix all ([1c7aabe](https://github.com/rvben/rumdl/commit/1c7aabeae1ff3295c4d9b16fd99e9605dd6221dd))
- **discovery**: match a rooted Windows path without a drive against absolute exclude patterns ([a021a02](https://github.com/rvben/rumdl/commit/a021a02948785c0e9253fe3eeff9a36094f5777e))
- **mdx**: pass the MDX recovery tests in builds without debug assertions ([adb5d17](https://github.com/rvben/rumdl/commit/adb5d17b6791116fe9ce661d99f90c4f4ea44a68))
- **cli**: mark fixed the finding the fix resolved when another says the same thing ([9061b88](https://github.com/rvben/rumdl/commit/9061b882b9ad318613f67a1a7197129019a115f0))
- **stdin**: write a piped document back unchanged when no fix applies ([6ed5b5b](https://github.com/rvben/rumdl/commit/6ed5b5b44a99b619b0e1b4edca6bd9ee346c0df1))
- **cli**: keep a diff out of JSON Lines output ([15a575b](https://github.com/rvben/rumdl/commit/15a575b956fafb8b20d62f240e8734e968914029))
- **cli**: list beside a diff the findings it leaves unfixed ([c5a5c7a](https://github.com/rvben/rumdl/commit/c5a5c7a4d47360299f146a4b231435362a6e1d05))
- **cli**: keep each Rust doc comment line's prefix when a fix adds or removes lines ([b48d4b6](https://github.com/rvben/rumdl/commit/b48d4b6d26317a52807f947a0e97e97c4258d575))
- **cli**: state each summary count once, with singular nouns for one ([fc451cb](https://github.com/rvben/rumdl/commit/fc451cb23c35524bf52eb01f257e31a571ac1248))
- **stdin**: honor fmt --check, fmt --diff and check --diff for piped documents ([bb95a6d](https://github.com/rvben/rumdl/commit/bb95a6d40c755edd509c5c15ca0c25a287457ad2))
- **cli**: print --diff and fmt --check output as a patch git apply accepts ([48af0f0](https://github.com/rvben/rumdl/commit/48af0f00e611e84958a21461866156d081de0284))
- **discovery**: exclude a named or piped file whenever a directory walk would skip it ([009e440](https://github.com/rvben/rumdl/commit/009e440d2fdda9b6c8e6a9a742737f1bf741a622))
- **stdin**: apply exclude patterns to --stdin-filename and --stdin-batch paths ([6cf7b89](https://github.com/rvben/rumdl/commit/6cf7b898e4c5e29b22daada1a6acfb96ced4759d))

## [0.2.73](https://github.com/rvben/rumdl/compare/v0.2.72...v0.2.73) - 2026-09-11

### Fixed

- **MD022,MD031,MD032,MD058**: count a comment-only line as a blank line ([b394e30](https://github.com/rvben/rumdl/commit/b394e303d44166aafa10c3518b054ef693e1d2b8))
- **MD057**: stop requiring index.md for directory links in filesystem mode ([c04ae4e](https://github.com/rvben/rumdl/commit/c04ae4e9bef6353800f8e9f392768dad15b79993))
- **MD051**: validate fragments in repository-absolute cross-file links ([ead5f39](https://github.com/rvben/rumdl/commit/ead5f39d48d2d15f594218da01896182d7874ba3))
- **parser**: stop reading headings inside blocks whose body is not Markdown ([59958b1](https://github.com/rvben/rumdl/commit/59958b124e5665e7c91a5ad7b9bd5ec9fdebe67d))
- **MD077**: carry a code block's interior indentation when reindenting its fence ([00c578d](https://github.com/rvben/rumdl/commit/00c578d6e0ea9d1070cdb4cfa1f19ae352c5e209))

## [0.2.72](https://github.com/rvben/rumdl/compare/v0.2.71...v0.2.72) - 2026-09-11

### Added

- **MD090**: add rule flagging horizontal rules directly before headings ([09dcae5](https://github.com/rvben/rumdl/commit/09dcae5357917835ed7d5132cd375351911dcfe2))

### Fixed

- **MD013**: end a sentence after a closing marker run of any shape ([e63206c](https://github.com/rvben/rumdl/commit/e63206c6dfec3d9ff862af94d4b41ffd99027f40))

## [0.2.71](https://github.com/rvben/rumdl/compare/v0.2.70...v0.2.71) - 2026-09-10

### Fixed

- **MD034**: do not report the tail of a schemed URI as a bare email ([a8df862](https://github.com/rvben/rumdl/commit/a8df8628b6a4b7b4e14f6bf3d07c641d678e1b41))
- **lsp**: write the mailto scheme when converting a bare email to a link ([600e229](https://github.com/rvben/rumdl/commit/600e229784352ce04c949bbb8d59bf82ba15a5d0))
- **config**: measure suggestion distance in characters, not bytes ([eabdf80](https://github.com/rvben/rumdl/commit/eabdf802fc69654e459224f4cf801b7f673ac257))
- **MD034**: emit a link, not an autolink, when fixing bare URLs in MDX ([98a6255](https://github.com/rvben/rumdl/commit/98a6255f7368e74e9f43be4c4fff9ae760118f65))
- **config**: suggestion panics on multibyte characters ([dd88a4a](https://github.com/rvben/rumdl/commit/dd88a4a7c83b1e1961dcf99fec9cb6ebbd35395f))

## [0.2.70](https://github.com/rvben/rumdl/compare/v0.2.69...v0.2.70) - 2026-09-10

### Fixed

- **mdx**: recover instead of crashing on unclosed JSX in a link label ([35de79c](https://github.com/rvben/rumdl/commit/35de79cc027cb023f989813f71ba056a14afa29e))
- **lsp**: index links whose paths contain parentheses ([bc5adc0](https://github.com/rvben/rumdl/commit/bc5adc0543bcc67725b3129e8d0830ce68162964))
- **MD057**: handle balanced parentheses in link paths ([b2a9ce9](https://github.com/rvben/rumdl/commit/b2a9ce9227c7763a2128f3b398a6bf1433977a08))
- **MD032**: respect suppression at each list boundary ([9aeb5f3](https://github.com/rvben/rumdl/commit/9aeb5f3aee37bf090fa16b13aaa9fe2dc1c80ab7))
- **MD087,inline-config**: ignore directives inside inline code spans ([749a7ea](https://github.com/rvben/rumdl/commit/749a7ea75b4bd73c4d8c2392d63c65eddefb490b))
- **stdin**: preserve original bytes when formatting is unchanged ([2c84470](https://github.com/rvben/rumdl/commit/2c844700a06515e73f52bfda8bbf3be013c1de57))
- **MD046**: align fence repairs with diagnostic edits ([443892e](https://github.com/rvben/rumdl/commit/443892eff39c01b5a2f0b85e951d4334cd082f36))
- **MD032**: preserve line endings in document fixes ([60bae56](https://github.com/rvben/rumdl/commit/60bae56f6601dcfc5d934a6f51d4d4bedb9443c8))

### Performance

- **MD024**: avoid cloned keys and redundant diagnostic work ([ffebf4e](https://github.com/rvben/rumdl/commit/ffebf4ee06a2cc0b49badb4c5b021d4b22684786))

## [0.2.69](https://github.com/rvben/rumdl/compare/v0.2.68...v0.2.69) - 2026-09-08

### Fixed

- **MD032**: recognize spaced nested blockquotes ([974540f](https://github.com/rvben/rumdl/commit/974540f2af6b72d48ff2451d86f3c232a278baca))
- **MD032**: separate lists from standalone code fences ([e335c58](https://github.com/rvben/rumdl/commit/e335c588257c604e67eb81313621ff275d4438e2))
- **mdx**: avoid parser panic on malformed Setext headings ([5e4a387](https://github.com/rvben/rumdl/commit/5e4a387e7360f6f3f8bd3de4403276da30d5fc80))
- preserve markdown containing merge conflicts ([8aabd3d](https://github.com/rvben/rumdl/commit/8aabd3d00cb628ae9bbdcce623daa27396c3b3ef))
- **deps**: remove unmaintained paste and atomic-polyfill ([e2ab5cb](https://github.com/rvben/rumdl/commit/e2ab5cb9f05023b865cca1560e6d6df45a62313a))

## [0.2.68](https://github.com/rvben/rumdl/compare/v0.2.67...v0.2.68) - 2026-09-07

### Fixed

- **MDX**: recognize Markdown links and images inside JSX elements, including generated reference tables, without requiring blank lines. This removes false MD091 warnings and lets normal link rules check the content. JavaScript expressions, JSX attributes, comments, and code are excluded, and link fixes preserve source labels and positions ([#801](https://github.com/rvben/rumdl/issues/801)).

### Performance

- Reduce regex locking and redundant rule work.
- Precompute proper-name lookups and streamline regex caching.

## [0.2.67](https://github.com/rvben/rumdl/compare/v0.2.66...v0.2.67) - 2026-09-06

### Fixed

- **code-block-tools**: survive a tool that exits without reading its input ([a3f2b15](https://github.com/rvben/rumdl/commit/a3f2b15b97322acd73cad495a44d705a17c9a2b5))
- **MD042**: do not report an image with an unparseable destination as an empty link ([600236e](https://github.com/rvben/rumdl/commit/600236e3a44195a65a1b2c3bfb8f4ba0bfdbad40))
- **code-block-tools**: report missing tool binaries instead of passing silently ([fd83c4b](https://github.com/rvben/rumdl/commit/fd83c4b339bdf0eab9a5e495e12f623c6b768de1))
- **code-block-tools**: report tool failures from the format path ([4f92370](https://github.com/rvben/rumdl/commit/4f9237086f6aba98c41c9d0ff0434bcbea0931ac))

## [0.2.66](https://github.com/rvben/rumdl/compare/v0.2.65...v0.2.66) - 2026-09-05

### Fixed

- **MD051**: GitHub-style anchors match GitHub.com for a `§` in the heading and for an emoji not surrounded by spaces (#854) ([d530737](https://github.com/rvben/rumdl/commit/d530737320831ba7adc40ebb7588d355ca7712f0)). A link written to the old slug is now reported, and MD073 regenerates the TOC entry of such a heading on its next fix; MD080 and the LSP heading rename use the same slug.
- **MD063**: recognize an ordinal wrapped in punctuation ([473bf51](https://github.com/rvben/rumdl/commit/473bf51d2d90bd4b1b090b7a9ff0bdddf12a3b0b))
- **MD013**: keep a link-only line inside the sentence it continues ([3e767ee](https://github.com/rvben/rumdl/commit/3e767ee0a506bc0b9d457c95455357856440d195))
- **MD013**: read require-sentence-capital when counting sentences ([8706780](https://github.com/rvben/rumdl/commit/8706780853c7203899dc1ecd45810650a6652098))

### Added

- **config**: apply inline --config overrides to the non-rule sections ([7737dca](https://github.com/rvben/rumdl/commit/7737dca50b1d03d49aa55afa615f31f1162cd8d0))
- **cli**: accept format as a hidden alias for fmt ([0cd9168](https://github.com/rvben/rumdl/commit/0cd9168491ec90291304fdb21d6d1dfdd91bbc7e))

## [0.2.65](https://github.com/rvben/rumdl/compare/v0.2.64...v0.2.65) - 2026-09-04

### Added

- **MD091**: add opt-in rule for markdown inside HTML blocks ([4333acf](https://github.com/rvben/rumdl/commit/4333acf54a400cb8283bb42e9513b464d57dbbf2))
- **cli**: add `--no-code-block-tools` and `--only-code-block-tools` mode flags (#829) ([fc410f7](https://github.com/rvben/rumdl/commit/fc410f77a2167e1229eebfcc8c6ccd269e818fe5))
- **config**: show every configuration section in `rumdl config` (#851) ([4dc0d30](https://github.com/rvben/rumdl/commit/4dc0d309c37c74409a656e4511114791ca72e75d))

### Fixed

- **config**: parse `[tool.rumdl.code-block-tools]` in pyproject.toml (#851) ([87b159d](https://github.com/rvben/rumdl/commit/87b159ded998e8e13b9062e4d36e18880841444f))
- **config**: report a malformed code-block-tools section ([ed1b7c5](https://github.com/rvben/rumdl/commit/ed1b7c5f3f234d119e6434c1ae5c7d9ebd4a978e))
- **config**: report the line length MD013 enforces ([a4bf2a7](https://github.com/rvben/rumdl/commit/a4bf2a72f8ab60053c5816f6f4d3c5c623e8ec6d))
- **config**: state that an empty section in `rumdl config` is empty ([cac7b76](https://github.com/rvben/rumdl/commit/cac7b76b19c5afa2a68d438584bd6ddc6a72ae14))
- **config**: print each code-block-tools setting on one line ([02ba15d](https://github.com/rvben/rumdl/commit/02ba15deb3da3a8e986cebe8ea15e613e26e0d3f))
- **MD046**: preserve code blocks during style conversion ([9f13f3b](https://github.com/rvben/rumdl/commit/9f13f3b0e66894aedcc22e6d6d5e8316c5685024))
- **MD063**: preserve the English first-person pronoun in sentence-case headings ([#845](https://github.com/rvben/rumdl/issues/845)) ([35b2df9](https://github.com/rvben/rumdl/commit/35b2df9065d64db1a5d83240851785aadfef5eba))
- **MD063**: honor pronoun boundaries and explicit ignores ([0604c03](https://github.com/rvben/rumdl/commit/0604c0374da7f104b0078b2d64ec52c9a73b5a51))

## [0.2.64](https://github.com/rvben/rumdl/compare/v0.2.63...v0.2.64) - 2026-09-03

### Added

- **flavor**: add preview support for GitHub Agentic Workflows (`gh-aw`), including imports and current conditional branch syntax ([39f7263](https://github.com/rvben/rumdl/commit/39f72633c59d23d93ce707aa148193872333e506))
- **Rust API**: add `MarkdownFlavor::GhAw`; downstream exhaustive matches must handle the new variant
- **MD089**: add opt-in cjk-spacing rule ([50f40a2](https://github.com/rvben/rumdl/commit/50f40a2f36a939be1ef7db2784e701cff2ca2af5))
- **MD089**: add configuration for cjk-spacing symbol sets ([868e933](https://github.com/rvben/rumdl/commit/868e9339ed9a00428837b5cbb391510a1f487f29))
- **unicode**: add is_cjk_letter predicate ([087e518](https://github.com/rvben/rumdl/commit/087e5182533f7d8c239e4ab2dc6a8e35a3305dc1))

### Fixed

- **MD013**: handle sentences ending before code spans in sentence-per-line reflow (#811, #812) ([576e2c1](https://github.com/rvben/rumdl/commit/576e2c16b97eedd556b030341b8babf9ab9ad133))
- **MD022**: accept per-level arrays during validation ([976087c](https://github.com/rvben/rumdl/commit/976087c503dcc363e2b3409ce9469c45c381cc2c))
- **MD051**: slug headings with the whitespace an anchor element leaves ([04cbfc2](https://github.com/rvben/rumdl/commit/04cbfc2141060d02b21a4fb9f0da64d9156fb1de))
- **MD057**: exclude Markdown-looking frontmatter strings from body link validation and workspace indexing ([39f7263](https://github.com/rvben/rumdl/commit/39f72633c59d23d93ce707aa148193872333e506))
- **MD041**: never move or promote headings across GitHub Agentic Workflow control boundaries ([39f7263](https://github.com/rvben/rumdl/commit/39f72633c59d23d93ce707aa148193872333e506))
- **MD063**: capitalize opening link labels in sentence case ([88ea8b7](https://github.com/rvben/rumdl/commit/88ea8b7982fc10b0d653776bf4cb5b1ea2e5331a))
- **MD073**: skip TOC entries for headings that slug to nothing ([41e2312](https://github.com/rvben/rumdl/commit/41e2312a54be99a3b39c7f88c93f3c63c6e3f714))
- **docs**: improve responsive accessibility ([4b54ce5](https://github.com/rvben/rumdl/commit/4b54ce5b99cfcbe5936999313e3de5cfbd80dc94))

## [0.2.63](https://github.com/rvben/rumdl/compare/v0.2.62...v0.2.63) - 2026-09-02

### Added

- **brand**: refine wordmark typography ([e871dcb](https://github.com/rvben/rumdl/commit/e871dcb1389e8a2717e4c9a58bdf3ebf0d5bc79a))
- **playground**: rebuild browser editor ([35e27df](https://github.com/rvben/rumdl/commit/35e27dfb50e197b2da73a6c17e14cdfb8ad829e0))
- **analytics**: classify aggregate referral sources ([3cc0ef2](https://github.com/rvben/rumdl/commit/3cc0ef2886253b74d9f6af43273259f6c82d2194))
- **brand**: add social previews and npm identity ([d6971f6](https://github.com/rvben/rumdl/commit/d6971f6588130241af2554c7763b1d6dd961c88d))
- **docs**: restore terminal capture colors ([eccf710](https://github.com/rvben/rumdl/commit/eccf7103f0ba6ab2e49347bd9bf7c3b544b9310c))
- **docs**: frame terminal capture ([084fc30](https://github.com/rvben/rumdl/commit/084fc30d015917f5e7d7f76e619516610e3b50b0))
- **docs**: use real terminal capture ([e417bae](https://github.com/rvben/rumdl/commit/e417bae755660862e4015649b66a6118273e7313))
- **docs**: replace hero proof with real terminal ([6c66a07](https://github.com/rvben/rumdl/commit/6c66a07ab37ac2495f43fd7447f3f483dcd22fd1))
- **docs**: sharpen homepage activation path ([a60b622](https://github.com/rvben/rumdl/commit/a60b622bc46b829392c73dd2281b4e2639b69a5b))
- **docs**: expose private adoption snapshot ([da299bb](https://github.com/rvben/rumdl/commit/da299bb35b249594dae489de517d18ce55a37874))
- **brand**: adopt Heading Pulse identity ([1a05c28](https://github.com/rvben/rumdl/commit/1a05c28a9a6f0341dd738f65a309499d5ef73dbe))
- **docs**: activate adoption analytics and reporting ([3a0b64f](https://github.com/rvben/rumdl/commit/3a0b64fc57563e3ddb122d7fd94f65e87226f5a2))
- **docs**: improve website and product documentation ([ad4ebf9](https://github.com/rvben/rumdl/commit/ad4ebf928eaf0c538c7992025c199ceae00f36ce))

### Fixed

- **deps**: update vulnerable development dependencies ([8489019](https://github.com/rvben/rumdl/commit/848901919f0cd1a12165fd7cee45c9cdaecbb31d))
- **MD051**: register HTML anchors as browsers resolve them ([e4615b0](https://github.com/rvben/rumdl/commit/e4615b0f4b626a7173dbe564215959df1f6ad954))
- **MD063**: preserve every inline HTML tag in headings ([e5de9cf](https://github.com/rvben/rumdl/commit/e5de9cfc00e886dc0e5983cc0e31969df43277f5))
- **MD073**: read TOC markers and heading anchors as rendered ([6a8eba2](https://github.com/rvben/rumdl/commit/6a8eba272c1dee410cdfa78145aac26b660d83cf))
- **MD061**: preserve matched term casing in diagnostics ([11bf7cd](https://github.com/rvben/rumdl/commit/11bf7cdc06e14c99d791a2515ba9b36006ab0a06))
- **MD029**: check parenthesized markers and ordered-only documents ([c67c96c](https://github.com/rvben/rumdl/commit/c67c96cce5460ff57bb345c4306c3c2f052643ba))
- **MD041**: promote only paragraph lines and measure title length in characters ([faba034](https://github.com/rvben/rumdl/commit/faba034c25410d6fe4431e58bc381190de72ec88))
- **MD026**: keep entity and emoji shortcode delimiters in headings ([ab0886d](https://github.com/rvben/rumdl/commit/ab0886dda33fd623ecbb9118fb5a539bcf48c9f3))
- **MD009**: honor br-spaces below 2 as no line-break exception ([39bba7c](https://github.com/rvben/rumdl/commit/39bba7c7bb3de07088869387c70fb82339c7b52f))
- **docs**: sharpen closing invitation ([32f8e33](https://github.com/rvben/rumdl/commit/32f8e336bd26eeb9ff502522c7d4a8e1c0e3049e))
- **docs**: clarify repository check actions ([136eb57](https://github.com/rvben/rumdl/commit/136eb5795d504664a393285d6616ac4e1a586519))
- **docs**: restore homepage documentation gateway ([db5ae8f](https://github.com/rvben/rumdl/commit/db5ae8f22533a44cfddeac4667e09d057ad90c92))
- **output**: show full Windows paths without the verbatim prefix ([2dbfd15](https://github.com/rvben/rumdl/commit/2dbfd15d2e112e14f7ce63230602eed2b8091766))
- **output**: drop the Windows verbatim prefix from SARIF artifact URIs ([c9a8758](https://github.com/rvben/rumdl/commit/c9a875892eab0e918f71be036a7d6f5f3f678fac))
- **output**: harden machine-readable formats ([3e2816d](https://github.com/rvben/rumdl/commit/3e2816df52231944a3a3b5b4f37aafe9434bb10c))
- **docs**: ignore out-of-contract adoption rows ([473620d](https://github.com/rvben/rumdl/commit/473620da5e4561c7ef5b48af209e3b6142ae224e))
- **docs**: enforce analytics event contract ([cc7d4c8](https://github.com/rvben/rumdl/commit/cc7d4c8394b0ba97075937d9a23bee2bd82b94e8))
- **docs**: make uvx the primary trial command ([3fc2727](https://github.com/rvben/rumdl/commit/3fc2727707efb010a76b570484355a994daae37f))
- **cli**: honour --disable all and disable = ["all"] in rumdl check ([22a3b37](https://github.com/rvben/rumdl/commit/22a3b37b053c87c0e5136eb76cbbe373d5d0191f))
- **docs**: bind production analytics dataset ([33f26c9](https://github.com/rvben/rumdl/commit/33f26c912720a0ee16c4d877746dc69ce9d845a6))
- **docs**: make homepage links verifiable ([df67325](https://github.com/rvben/rumdl/commit/df6732530a3ecbace4f4eb58f6479994d62a578b))

## [0.2.62](https://github.com/rvben/rumdl/compare/v0.2.61...v0.2.62) - 2026-08-27

### Added

- **flavor**: add support for Markdown with Gherkin (MDG) ([db62377](https://github.com/rvben/rumdl/commit/db62377aa7e63865f682bf16d790c6ff5eb40b31))

## [0.2.61](https://github.com/rvben/rumdl/compare/v0.2.60...v0.2.61) - 2026-08-26

### Added

- **cli**: add `--stdin-batch` for NUL-framed multi-document linting and `--stdin-batch-closed-world` for supplied-document-only link resolution ([9ae854b](https://github.com/rvben/rumdl/commit/9ae854ba307cca36e8a310c3ac8a4366527e62ef))

### Fixed

- **lint-context**: stop reading a lazy continuation as a setext underline ([2c486b7](https://github.com/rvben/rumdl/commit/2c486b7e3cb45ffe666dc985275ddd0c60c92087))
- **cli**: stop rewriting Rust source when formatting doc comments ([dc1eb6a](https://github.com/rvben/rumdl/commit/dc1eb6aed31d0fe85021b7375afa2968cc34dc43))
- **cli**: report document-level fixes as fixed ([7e767a9](https://github.com/rvben/rumdl/commit/7e767a9746e8d74051c6a3c6953af5e68946290c))
- **cli**: resolve canonical stdin batch target paths ([134347b](https://github.com/rvben/rumdl/commit/134347b3442779eca7656601464138315409fe83))
- **MD057**: respect closed-world self-reference policy ([48675c1](https://github.com/rvben/rumdl/commit/48675c13ccbfe5e492cd95263a39883a5c8ea5e4))

## [0.2.60](https://github.com/rvben/rumdl/compare/v0.2.59...v0.2.60) - 2026-08-22

### Fixed

- **deps**: update h2 to 0.4.16 ([a650302](https://github.com/rvben/rumdl/commit/a6503022a5b0268138fbec2068d8e9a7abd27e64))

## [0.2.59](https://github.com/rvben/rumdl/compare/v0.2.58...v0.2.59) - 2026-08-22

### Fixed

- **MD033**: ignore escaped HTML tag openers ([eaa4075](https://github.com/rvben/rumdl/commit/eaa4075d665f8174256ddbeb21ecb8d64f34525a))
- **config**: match absolute patterns through symlinks ([5dd6158](https://github.com/rvben/rumdl/commit/5dd615823eb3128009dd0534829f18e96a73a2c6))
- **MD013**: stop reflow from joining a setext heading into its underline ([9ec9e17](https://github.com/rvben/rumdl/commit/9ec9e17458f45c6e621de3352a678870c71441e3))

## [0.2.58](https://github.com/rvben/rumdl/compare/v0.2.57...v0.2.58) - 2026-08-19

### Added

- **wasm**: load extends chains from embedder-supplied config files ([e7c7d8f](https://github.com/rvben/rumdl/commit/e7c7d8f9fa64f1a74195f52cae9d328a8fae9389))

## [0.2.57](https://github.com/rvben/rumdl/compare/v0.2.56...v0.2.57) - 2026-08-18

### Fixed

- **MD013**: let a sentence open with a number under require-sentence-capital ([5060333](https://github.com/rvben/rumdl/commit/5060333b9237cf0f63b095df388d65e8b01799f5))
- **lsp**: keep a CRLF document's line endings through fixes and code actions ([c88a7da](https://github.com/rvben/rumdl/commit/c88a7da9afc9738b5be40a0dd4a233d273ec11e2))

## [0.2.56](https://github.com/rvben/rumdl/compare/v0.2.55...v0.2.56) - 2026-08-18

### Fixed

- **MD076**: attach its edit to each warning so the CLI reports it fixable ([a10f6c8](https://github.com/rvben/rumdl/commit/a10f6c8b63c1bd853be7c35e5f48af8d85df91c7))
- **MD076**: analyse each nested list on its own spacing ([eb2d9d8](https://github.com/rvben/rumdl/commit/eb2d9d8a012c20685179c7f056d73bbe211e8a67))
- **MD064**: judge column alignment per list so a nested item keeps its parent's exemption ([9ea97d1](https://github.com/rvben/rumdl/commit/9ea97d1d6456bcb6bd81ef827ac6f592871ee432))
- **MD076**: measure a list item's nesting level in columns as the block tracker does ([15ba409](https://github.com/rvben/rumdl/commit/15ba4091b1360a3e6d58c120fc6e4edc9e9c1981))
- **MD032**: measure list indent in columns so a tab nests and continues an item ([bd197b0](https://github.com/rvben/rumdl/commit/bd197b04dcdf6ad09b5bd3a0a7c4c66fbc5702ff))
- **MD013**: read sentence openers off the parse and honour reference definitions ([78bafa9](https://github.com/rvben/rumdl/commit/78bafa98acee48919c35ac5dfe418656b1918ddb))
- **MD032**: measure an HTML opener's indent in columns against every open item ([56944fc](https://github.com/rvben/rumdl/commit/56944fc9976dd204418a0abbf7165e6157db113b))
- **MD013**: keep links, images, math and HTML whole in sentence reflow ([72871b9](https://github.com/rvben/rumdl/commit/72871b984b7bf2b7374735f02dca766fab7c0a37))
- **code-block-tools**: resolve Windows tool names the way Command::new does ([a005be4](https://github.com/rvben/rumdl/commit/a005be4f124509f817417c9c71a8e17edcfb7530))
- **MD032**: let an HTML block or fence at short indent end a list ([75d49a8](https://github.com/rvben/rumdl/commit/75d49a80dca7290c6619a4de8db2b6e055e925e5))
- **MD032**: keep a Quarto div fence out of the lazy-continuation check ([98242fd](https://github.com/rvben/rumdl/commit/98242fd41515bd10080312ad94ddd1efac582288))
- **MD013**: run reflow after every rule that rewrites inline content ([aabb420](https://github.com/rvben/rumdl/commit/aabb4209f283cc6e9f36d1c908fc5be7a8675bc9))
- **MD046**: classify indented code blocks from the line above's verdict ([e8004fb](https://github.com/rvben/rumdl/commit/e8004fbff767ea7d59e172f83df582b64aee6784))
- **MD032**: treat under-indented text and no-space # lines as lazy continuations ([3e60005](https://github.com/rvben/rumdl/commit/3e60005ef9a010fc83df31c9750c8fa01ed26c54))
- **code-block-tools**: resolve tools in-process instead of spawning which ([fb3e5d8](https://github.com/rvben/rumdl/commit/fb3e5d81d70d0a7f62651df2866d9d129ff0763f))
- **MD057**: invalidate cache when link targets change ([f6ae68f](https://github.com/rvben/rumdl/commit/f6ae68fb22e7373b68b29adde3f8b113a7af2651))
- **MD075**: require an outer pipe on orphaned table row candidates ([66d8d12](https://github.com/rvben/rumdl/commit/66d8d12c013543df57192bacb639b92b0870d4b9))
- **MD034**: recognize reference definitions whose label escapes a closing bracket ([f024e4d](https://github.com/rvben/rumdl/commit/f024e4df3b3080c7cd35b0b527429a22e398f814))

## [0.2.55](https://github.com/rvben/rumdl/compare/v0.2.54...v0.2.55) - 2026-08-13

### Fixed

- **lsp**: honor per-directory config across workspace features ([2c7670f](https://github.com/rvben/rumdl/commit/2c7670fb5ba5bf156bd9756111da80559f3c4c92))
- **core**: align path-aware document processing across adapters ([7285b7a](https://github.com/rvben/rumdl/commit/7285b7ad7b1c9d3a7ec17b59f93704dfaa38b9dc))

### Performance

- **lsp**: construct workspace index rules directly ([864e42a](https://github.com/rvben/rumdl/commit/864e42a891364827bb98cbc908affe17a0241d14))

## [0.2.54](https://github.com/rvben/rumdl/compare/v0.2.53...v0.2.54) - 2026-08-11

### Added

- **action**: add a command input to run rumdl fmt ([9b59bff](https://github.com/rvben/rumdl/commit/9b59bffc64f1038ce99c6645fa12fa6247673240))
- **action**: add install-only input to skip linting ([aa0c604](https://github.com/rvben/rumdl/commit/aa0c6048af8bf798dd6102d78fc95383a9069047))
- **MD010**: add ignore-code-languages to exempt fence languages from tab checks ([21b56d0](https://github.com/rvben/rumdl/commit/21b56d038ace5943370aa628d6cf088263c5abdf))

### Fixed

- **config**: honor the markdown attribute on every block-level element ([6f88d71](https://github.com/rvben/rumdl/commit/6f88d71c1bd0a06230da193a848c17f5763fde5f))
- **links**: stop parsing reference links and images inside HTML blocks ([8829f6b](https://github.com/rvben/rumdl/commit/8829f6b722c67a45a6c8f207e56473c9b8913f9d))
- **html-blocks**: keep a nested raw-text element from opening its own block ([27d96bb](https://github.com/rvben/rumdl/commit/27d96bbf978a53fddc93ca1519da48e8df97fb7c))
- **code-block-tools**: stop a linter in a format slot from overwriting the block ([a40d7da](https://github.com/rvben/rumdl/commit/a40d7daac542db2a5db83c065e43e54b0b6d6991))
- **code-block-tools**: report findings at the line they belong to ([31cc6cb](https://github.com/rvben/rumdl/commit/31cc6cba6e82091cf2dbd161f3c621feb98a606e))
- **code-block-tools**: bound a hanging tool by its timeout and stop respawning it ([6ce8a1d](https://github.com/rvben/rumdl/commit/6ce8a1d214a6749bfec5cd0fa07228a30a9b373e))
- **action**: add rumdl to PATH so later workflow steps can call it ([98baf60](https://github.com/rvben/rumdl/commit/98baf602371b04281e2280f90fe0bb4f5e8fd068))

## [0.2.53](https://github.com/rvben/rumdl/compare/v0.2.52...v0.2.53) - 2026-08-10

### Fixed

- **tables**: find a table's extent in the document's flavor ([ad139af](https://github.com/rvben/rumdl/commit/ad139af7aa11904768588fdac7fb10eca1ad3051))
- **tables**: quoted brackets and a blank target are not a wikilink ([a8aed70](https://github.com/rvben/rumdl/commit/a8aed70e3d5599f5759f46a412b2db48c2d3e9d1))
- **lsp**: a rescan keeps an open buffer only where a file still is ([8e16303](https://github.com/rvben/rumdl/commit/8e16303a900ea20e07e57c7dbb82115f74b13c51))
- **lsp**: keep an open document indexed from its buffer ([ea30cca](https://github.com/rvben/rumdl/commit/ea30ccac9c3ecef75d8863a9c83d996857cd0a6f))
- **lsp**: index what an editor is showing when the workspace is rescanned ([0d8eacc](https://github.com/rvben/rumdl/commit/0d8eacc81c99bef35c9aa5e5fe58c362e5d5073b))
- **lsp**: stop an evicted file from being put back by a waiting disk read ([5644516](https://github.com/rvben/rumdl/commit/5644516f37fd5fe7ac177406777d57bd173d6982))
- **md075**: ignore Obsidian wikilink aliases in prose after tables ([dda35d5](https://github.com/rvben/rumdl/commit/dda35d54d654b3aa54410faa779aa4af4f9cf2f0))
- **md084**: stop deleting line endings as invisible characters ([e6ca26e](https://github.com/rvben/rumdl/commit/e6ca26ebfa1d76aaa628f3b060231f048159b875))
- **rules**: report a multi-line link's range on the line it ends on ([2e1fde5](https://github.com/rvben/rumdl/commit/2e1fde59e2ec9566674a9314a504f190160cfe37))
- **config**: break "did you mean" ties by name instead of by key order ([23fafd9](https://github.com/rvben/rumdl/commit/23fafd96f45caca63ee9c42ad63b237dbb43cba5))
- **lsp**: keep a pending edit when a file is only evicted from the index ([1e34c47](https://github.com/rvben/rumdl/commit/1e34c4726adbebf7d63bb4e7cf48046b014240fb))
- **lsp**: drop a pending edit when its file is deleted ([f718eca](https://github.com/rvben/rumdl/commit/f718ecafb671a9ace9426e0b158fbe10f5789a1b))
- **md038**: include the closing backtick in the reported range ([128b9a1](https://github.com/rvben/rumdl/commit/128b9a190c745b8d38a9d8ec94a651e800051e1f))
- **md038**: stop deleting a line when trimming a multi-line code span ([e2e27ac](https://github.com/rvben/rumdl/commit/e2e27ac6d8da74f0741ab11b3c2589cce028dcf8))
- **md018**: recognize tags that start with a digit ([6237384](https://github.com/rvben/rumdl/commit/6237384fdfe98e6b156dc7bbe50dbe5b0a206fe2))
- **lsp**: stop publishing diagnostics for files that were never opened ([8b89584](https://github.com/rvben/rumdl/commit/8b895847da2050cae10658739ac81a8b313fd1b1))
- **lsp**: refresh cross-file diagnostics when the workspace index changes ([eecda03](https://github.com/rvben/rumdl/commit/eecda03825d251384e64b9d70135417ffab4fd32))

## [0.2.52](https://github.com/rvben/rumdl/compare/v0.2.51...v0.2.52) - 2026-08-05

### Fixed

- **md012**: report blank lines before a code block that ends the document (#791) ([e897556](https://github.com/rvben/rumdl/commit/e897556460ba0209ad9e768ae64ec5579e1715bc))
- **rules**: treat a template shortcode tag as opaque markup ([6962184](https://github.com/rvben/rumdl/commit/696218496edc7c1aa9403a970311fb19085930f9))
- **cli**: report a piped document's findings on stdout like every other run ([47f8a50](https://github.com/rvben/rumdl/commit/47f8a50d7cf8cf98754a13cfe2adb12868d05a89))

## [0.2.51](https://github.com/rvben/rumdl/compare/v0.2.50...v0.2.51) - 2026-08-05

### Added

- **md088**: normalize quotes and dashes to ASCII (#763) ([52e9844](https://github.com/rvben/rumdl/commit/52e9844aa1bd7bb96e4a59e12719cc6332218616))

### Fixed

- **config**: keep a file's per-file-ignores out of the workspace index it feeds ([2bb0ce7](https://github.com/rvben/rumdl/commit/2bb0ce7cf02be7780f0b055fa8f8d1c75160ef5c))
- **md051**: validate cross-file link fragments for a document read from stdin ([e215c65](https://github.com/rvben/rumdl/commit/e215c65716059dde61abe64bf5485e3e74f7065b))
- **md051**: report a broken fragment on a query-string destination once ([7c8390f](https://github.com/rvben/rumdl/commit/7c8390f9bdb3ce8bd5ef4954f7836cbd4ab74528))
- **md088**: leave modifier letters and math notation alone ([56dbf0f](https://github.com/rvben/rumdl/commit/56dbf0fefe7d5847c2d64d66e7a168f7f812cd2d))
- **config**: report the effective rule lists from `config get global.*` ([5db8f0c](https://github.com/rvben/rumdl/commit/5db8f0cb4be1fb849640e9d8740bb33a7e9ddcc7))
- **config**: answer `config get` for every key rumdl accepts ([ecce820](https://github.com/rvben/rumdl/commit/ecce8202121ea2964a4cff5423e1f0564e33b516))
- **md035**: publish the horizontal rule style the rule enforces ([77c8c65](https://github.com/rvben/rumdl/commit/77c8c659b93cf28467308ef130a759e59e9a6a6e))
- **config**: accept every config key a rule actually reads ([8ec7bba](https://github.com/rvben/rumdl/commit/8ec7bbabd9bc4f317753be92eb70eba5fad286bf))
- **lsp**: identify documents by the same resolved path as the index ([78f4aa0](https://github.com/rvben/rumdl/commit/78f4aa0cce24508d10dd0048b17ddb72c549249d))
- **lsp**: keep frontmatter values out of find-references results ([499b005](https://github.com/rvben/rumdl/commit/499b00523f646173f01dd2883cce3f9ff48f1324))
- **md051**: index cross-file links independently of frontmatter config ([ca7b93e](https://github.com/rvben/rumdl/commit/ca7b93ecd679398440d6c879a5ca692ee880616e))
- **lsp**: build the workspace index from the rules the CLI uses ([b7a293c](https://github.com/rvben/rumdl/commit/b7a293cf6d4bbb92137260c80eed2bed8239571a))
- **md051,md080**: resolve the anchor style per file, not once from the global flavor ([8e09304](https://github.com/rvben/rumdl/commit/8e0930468622aeb1b346c68e677e1a4a31654498))

## [0.2.50](https://github.com/rvben/rumdl/compare/v0.2.49...v0.2.50) - 2026-08-04

### Added

- **md077**: support fixed continuation indent config (#786) ([fea6322](https://github.com/rvben/rumdl/commit/fea63227ae14db43956303a2bbae97ac41d7f68c))

### Fixed

- **md065**: leave markers alone inside a block that hides its content ([2654364](https://github.com/rvben/rumdl/commit/26543648458feb2111e46ec6e6cbb301917636d5))
- **md065**: report thematic breaks written with spaces between markers ([1d29236](https://github.com/rvben/rumdl/commit/1d292366b43bf2dbcc20d1f22ceb0e6fb73652ab))
- **md076**: ask the parser whether a list item's block is really fenced ([fd616c2](https://github.com/rvben/rumdl/commit/fd616c2c31009eb8b39d29836b2ef7b51242e8a6))
- **md022**: require a blank line below a heading above a spaced thematic break ([27120f2](https://github.com/rvben/rumdl/commit/27120f25a9b620fcc0f827ed77b97f2f6b57f4f4))
- **MD076**: preserve fenced list item spacing (#788) ([2d60067](https://github.com/rvben/rumdl/commit/2d60067a2ff5e38875919c7c57190b77f8d7eb9f))
- **md022**: use the same list test below a heading in check and fix (#790) ([ef926b7](https://github.com/rvben/rumdl/commit/ef926b78500015769c23423ebbcf9e332de87385))
- **md040**: locate the fence a list marker holds instead of assuming the indent ([6099a6c](https://github.com/rvben/rumdl/commit/6099a6c11d687480bdaf82f01d8f9695d5998570))
- **md077**: keep the strict-flavor minimum as a floor under a configured indent ([cfaad2e](https://github.com/rvben/rumdl/commit/cfaad2e072c5a69a9e28b9678b126c7f3642b9d4))
- **md077**: reject a configured indent of 0 ([1ac97a3](https://github.com/rvben/rumdl/commit/1ac97a338a109ddc91eee3db557c5798402f8a72))
- **md077**: accept the indent option instead of reporting it as unknown ([cba175c](https://github.com/rvben/rumdl/commit/cba175c0bb148b9a9f5b5dc4082aa00f46da815c))
- **md013**: stop exempting a complete link followed by a parenthesized aside ([722fad6](https://github.com/rvben/rumdl/commit/722fad6984692318160f7ddce71b55701c20d280))
- **md013**: keep nested links intact when reflowing emphasis spans (#779) ([cb65237](https://github.com/rvben/rumdl/commit/cb652371b3f498df009ef4b1018b49efcc1388c6))
- **md013**: exempt standalone links with nested markup or unresolved references (#781) ([2c52283](https://github.com/rvben/rumdl/commit/2c52283cb6906f6620cfd3986b3d4dc300175e5e))

## [0.2.49](https://github.com/rvben/rumdl/compare/v0.2.48...v0.2.49) - 2026-08-02

### Security

- **config**: keep an extends target's path and contents out of messages about it ([72bcb49](https://github.com/rvben/rumdl/commit/72bcb49ad8cb07d836b048196a7e54a09b202661))

  An `extends` value is expanded from the environment before it is resolved, so naming the
  resolved path in an error or warning printed environment variable values wherever that
  message went, which under CI is the build log. `extends` also points at an arbitrary path,
  so a target that is not valid TOML had its offending line quoted back. A file reached
  through `extends` is now named by the reference as written, and its own text is never
  repeated. A config you name yourself is unchanged, and `rumdl config`, the language server's
  report to its editor, and `RUST_LOG=debug` still show resolved paths.

  Reported privately by Shuvam Kumar.

### Fixed

- **md072**: keep every trailing newline when sorting frontmatter keys ([a5e7c40](https://github.com/rvben/rumdl/commit/a5e7c4030a18f66bdfbd2c270935eb9d6686511a))
- **fix-utils**: measure fix ranges against the content the rule read ([2ed4238](https://github.com/rvben/rumdl/commit/2ed423868e0a8771395fbc1c12b365793f8de9f9))
- **md044**: read a wikilink's display text, not the page name it hides ([51d584e](https://github.com/rvben/rumdl/commit/51d584e6f8eef7f728897a9bd348093d696f3f91))
- **md039**: keep wikilinks and nested images intact when trimming link text ([aabd859](https://github.com/rvben/rumdl/commit/aabd85940900d035a1daf2387ef4e26857e1f01d))
- **md045,md057,md044**: stop reporting wiki embeds as images ([1147d17](https://github.com/rvben/rumdl/commit/1147d1788809ab70c50af4cdcdb802edc2d4c77b))
- **md058,md065**: preserve the trailing newline when inserting blank lines (#783) ([0ba54ce](https://github.com/rvben/rumdl/commit/0ba54cefdf0405d27bd23fb6e69c4b4ad854d133))
- **md013**: track line numbers in BlockBuilder for list reflow (#780) ([56e2b3f](https://github.com/rvben/rumdl/commit/56e2b3f13dc94c6532f99095482e33a1c56db383))
- **mkdocs**: read an indented code block inside a container body as code ([9439134](https://github.com/rvben/rumdl/commit/94391349bc613e38c115b646cc3d66dfebe9ea89))
- **md087,inline-config**: judge directives in indented container bodies ([9285de1](https://github.com/rvben/rumdl/commit/9285de1fa70bffdd291377c71ab5fc74a9620371))

### Performance

- **md038**: judge nested backticks against the outermost spans on a line ([b02ea88](https://github.com/rvben/rumdl/commit/b02ea886d28036c6a920fc0c40f4c466ba2b6f87))

## [0.2.48](https://github.com/rvben/rumdl/compare/v0.2.47...v0.2.48) - 2026-08-01

### Added

- **md087**: report inline disable comments that suppress nothing ([40fc37d](https://github.com/rvben/rumdl/commit/40fc37da50885e83c32d49cb1ae9dc7a853416fc))
- **md051,md057**: check path-shaped frontmatter values behind an option ([98a0ff0](https://github.com/rvben/rumdl/commit/98a0ff0d24972a34c30d4665cdd6d03108925ee5))
- **md033**: add allowed-inside and a no-markdown-equivalent allowlist value ([cb0ba51](https://github.com/rvben/rumdl/commit/cb0ba510845caba5b67a7c9bce40516b6227b76f))
- name rules by their readable name in generated output ([3b196d8](https://github.com/rvben/rumdl/commit/3b196d806a1d04117aaedaea7e2ca7669bc5d4a9))
- **md082**: add allow-parent-headings to accept a heading with subsections ([662d570](https://github.com/rvben/rumdl/commit/662d5702ac130ff2485ba9a210eb0289baccaadd))
- **md040**: add custom-languages for fence labels Linguist does not know ([1eda9f4](https://github.com/rvben/rumdl/commit/1eda9f4bcdd7a37e8b9f17be3c9fc72e1b568c5e))
- **md086**: add rule for unclosed comment delimiters ([6cbd27f](https://github.com/rvben/rumdl/commit/6cbd27ffb6571839daff260570dfe6c382fd50a3))
- **md057**: report relative links that point at their own file ([7fd85fe](https://github.com/rvben/rumdl/commit/7fd85fe7721df71c9bc41cadf0ed0afdd2cf1f64))
- **lsp**: report inline config problems as diagnostics ([20acc02](https://github.com/rvben/rumdl/commit/20acc02eb829ab7083270c8b857ab7a49437c83a))

### Fixed

- **md063**: name the documented style spellings when a style is invalid ([5476db8](https://github.com/rvben/rumdl/commit/5476db821c40749ed8adbd431930c157b5e06179))
- **md013**: exempt an HTML-only line in a blockquote inside a list item ([98e5d34](https://github.com/rvben/rumdl/commit/98e5d34e2016fc1c7178fba7f3219e56553eae6b))
- **md013**: exempt nested standalone links ([3be374e](https://github.com/rvben/rumdl/commit/3be374e51ddd045e9cc8a2ebaf5d33312ba1a60d))
- **md013**: adjust paragraph reflow limit for common indent ([2f7c68e](https://github.com/rvben/rumdl/commit/2f7c68e2796b1cb4ab6f59be9955124da6e25b91))
- **md032**: avoid warning on pseudo-list markers after recognized lists ([71e6ff5](https://github.com/rvben/rumdl/commit/71e6ff5601935ba39a7292ec886cdc54542e76cf))
- **md062**: preserve parentheses in link destinations ([8ec2eea](https://github.com/rvben/rumdl/commit/8ec2eeab65b3d40e7e749acefeed4f82a5e37b9d))
- **md051**: resolve cross-file links whose path carries a query string ([8876d46](https://github.com/rvben/rumdl/commit/8876d46993a13f390465b1b876ba060530d71d6c))
- **md051,md057**: read frontmatter in documents that hold no body links ([5f35562](https://github.com/rvben/rumdl/commit/5f35562156f05076005e062e09438610cb791385))
- **md040**: take disabled fences out of the label vote by the shared state ([dd7011d](https://github.com/rvben/rumdl/commit/dd7011d474f366b7eaadc4681a32c0454abc5d14))
- **md040**: honor a rule alias in a disable comment ([7b86267](https://github.com/rvben/rumdl/commit/7b86267773a127f667b81d8402070629d8a616e6))
- **md040**: reject custom-languages entries containing whitespace ([651a7ec](https://github.com/rvben/rumdl/commit/651a7ec134d1436b6f7bf76c3f19028b61652a7f))
- **md040**: stop normalizing fence labels to an invalid preferred alias ([7c10626](https://github.com/rvben/rumdl/commit/7c10626c7d73ec756e85ca20495672d33a7e59b6))
- **config**: apply map-valued rule options set in rumdl.toml ([a8ff5b6](https://github.com/rvben/rumdl/commit/a8ff5b6073e8b8a2aa12e3fd8015363108b08899))
- **inline-config**: ignore directives inside indented code blocks ([fee4d6f](https://github.com/rvben/rumdl/commit/fee4d6f12a76319f1381d9191f7bb0c9dae44e14))
- **config**: warn when an inline enable targets a per-file-ignored rule ([3c3837f](https://github.com/rvben/rumdl/commit/3c3837f468e45aa08114274321b010dcf489ba85))
- **lsp**: measure diagnostic positions in UTF-16 code units ([3cb34b4](https://github.com/rvben/rumdl/commit/3cb34b4c6d37508f79492d84b9975c28eb04a936))
- **comments**: read an unclosed comment in a container body, not in code ([85bd3f8](https://github.com/rvben/rumdl/commit/85bd3f8b6f9be657b8f7d93b87c988fdfd7479db))
- **comments**: hide the block an unclosed `<!--` opens from every rule ([27c247c](https://github.com/rvben/rumdl/commit/27c247c9458dd7c3845d59052458ec52e10c30bd))
- **md086**: keep reporting an Obsidian opener below an unclosed HTML one ([a05dff9](https://github.com/rvben/rumdl/commit/a05dff9f4152cd9f0aa7dc770a74a87bf07886af))
- **md086**: don't report a comment opener the other syntax hides ([4d589a1](https://github.com/rvben/rumdl/commit/4d589a1f6caf218256932ef6c5c1d02b2184cc55))
- **comments**: ignore Obsidian comment delimiters inside front matter ([441a0a4](https://github.com/rvben/rumdl/commit/441a0a40c3fc9710155a197086efe1ee9464c054))
- **comments**: ignore comment delimiters inside front matter ([dded694](https://github.com/rvben/rumdl/commit/dded694b43c07221b5c62d53bb2ae448aa917289))
- **comments**: end an HTML comment at the first --> after the opener ([274166a](https://github.com/rvben/rumdl/commit/274166a47c74e2e53e9a7ac604c2154c8722a772))
- **md057**: keep search paths a fallback when matching a link to its own file ([26e88cc](https://github.com/rvben/rumdl/commit/26e88cc2fd82e791faccf5de7e39bb85d2d41a7d))
- **md057**: anchor reference definition fixes to the link destination ([b930b71](https://github.com/rvben/rumdl/commit/b930b71f0197133eb5c4fe21325a05183cccc367))
- **lsp**: use defaults when a workspace root's own scope cannot be resolved ([d1777ce](https://github.com/rvben/rumdl/commit/d1777ce975b182c50e63c772d96f0cfd04bf7f64))
- **cli**: count fixes a document enables with an inline configure-file comment ([f17a5eb](https://github.com/rvben/rumdl/commit/f17a5eb48fb62072f81393c816b0d0b66015a89e))
- **lsp**: resolve a secondary workspace root's own configuration ([41b9a22](https://github.com/rvben/rumdl/commit/41b9a22b8d4a367b6fcebe4d3c1091d545df34ce))
- **cli**: count an unloadable subdirectory config as a config warning ([648aa72](https://github.com/rvben/rumdl/commit/648aa72cec173416e543b2f388de80290fb32d93))
- **md041**: report the fix capability its opt-in fix enables ([ed30c9a](https://github.com/rvben/rumdl/commit/ed30c9a1d933a237424a66361bc06a0332e925f8))
- **lsp**: resolve workspace configuration from the workspace root ([8e0fcee](https://github.com/rvben/rumdl/commit/8e0fceea149e2bac4ad6716737257077462e77ce))

### Performance

- **md062,lint-context**: scan link escapes in one forward pass ([8fff82b](https://github.com/rvben/rumdl/commit/8fff82bdbc0caf7f655335c6d161fe3d2215cf06))

## [0.2.47](https://github.com/rvben/rumdl/compare/v0.2.46...v0.2.47) - 2026-07-31

### Added

- **md084**: flag deprecated and markup-unsuitable Unicode code points ([bac271b](https://github.com/rvben/rumdl/commit/bac271b8afc1c965bfdc86985853645532e7325a))
- **md013**: measure reflowed lines with the check's length exemptions ([2063a81](https://github.com/rvben/rumdl/commit/2063a8163b684375771080924b95b061c0e11c67))

### Fixed

- **md013**: take the space before an inline span from the source ([038dc39](https://github.com/rvben/rumdl/commit/038dc398bf807d612d6aa965b353177d1d29b886))
- **md084**: report invisible characters orphaned mid-line by an annotation delimiter ([a3e6152](https://github.com/rvben/rumdl/commit/a3e6152bade0f901dcdb726632a161b8ed42502c))
- **md084**: keep orphaned selectors visible beside an annotation delimiter ([4a2dec0](https://github.com/rvben/rumdl/commit/4a2dec02509322cd9060e802df9f2dff75e36d73))
- **md084**: keep the removal fix for invisible deprecated code points ([ab37e5d](https://github.com/rvben/rumdl/commit/ab37e5d360d7a6eb03698dc429bfa29a0f9c850f))
- **md013**: keep protecting an element a reflow break carried forward ([d86470b](https://github.com/rvben/rumdl/commit/d86470ba71a7b2deb834ec8d8879680f22b97f52))
- **md013**: break semantic lines only where the source has whitespace ([3fd88b7](https://github.com/rvben/rumdl/commit/3fd88b7900413e70ce8bc79fae4d61ecc98efb92))

## [0.2.46](https://github.com/rvben/rumdl/compare/v0.2.45...v0.2.46) - 2026-07-29

### Fixed

- **discovery**: stop reading gitignores above the repository root ([2ff6e98](https://github.com/rvben/rumdl/commit/2ff6e98189a70937e924f92b3111c0c38d7041ae))
- **cli**: lint markdown files whose extension is capitalized ([baece97](https://github.com/rvben/rumdl/commit/baece97c34fdbdfb26b4b5f59f52ee678d62a0de))
- **cli**: report why a run checked no markdown files ([f0a0c61](https://github.com/rvben/rumdl/commit/f0a0c61b7946720bbe5c66c582975944cf260628))
- **md013**: keep a quoted question inside its sentence when splitting ([2cef5ec](https://github.com/rvben/rumdl/commit/2cef5ece7c8a554ee1a44542a07a00d635b89ec8))

## [0.2.45](https://github.com/rvben/rumdl/compare/v0.2.44...v0.2.45) - 2026-07-28

### Fixed

- **md013**: keep every word when a sentence boundary falls inside emphasis ([207823b](https://github.com/rvben/rumdl/commit/207823b664ea5ca34c2c7c1ec5b2335366ea5b17))
- **md037**: don't flag text between emphasis spans when a span wraps ([17db4f9](https://github.com/rvben/rumdl/commit/17db4f9437bd7f63fee5f552712cd6503caa2d48))

### Changed

- **md013**: reflow output changed for emphasis spanning several sentences. In
  `sentence-per-line` and `semantic-line-breaks` modes, `**First. Second.**` now
  becomes `**First.\nSecond.**` instead of `**First.**\n**Second.**`. Reopening the
  markers on each line replaced the sentence-separating space with a marker pair,
  which deleted the space and, on many inputs, whole words. A line break inside a
  span is whitespace in CommonMark, so the rendered output is unchanged.

## [0.2.44](https://github.com/rvben/rumdl/compare/v0.2.43...v0.2.44) - 2026-07-28

### Added

- **config**: read .editorconfig when a project opts in ([c215175](https://github.com/rvben/rumdl/commit/c215175d87500b0ef0ef23fbcf193b580ced884d))
- **md085**: add opt-in rule for paragraph continuation indentation ([f929e82](https://github.com/rvben/rumdl/commit/f929e82a06a3dbde8d827ed64bd248020fcd0246))
- **md063**: add sentence-case-restart-after option ([498d922](https://github.com/rvben/rumdl/commit/498d92285eb16c69f0f5d29b31d733b4c54685c1))
- **md041**: add allow-preamble option ([72ca4f4](https://github.com/rvben/rumdl/commit/72ca4f461c00fb7e65ee1c2d4d7bf1455cb5cdbc))
- **md013**: add math-blocks option to exempt display math from the length check ([e75ea67](https://github.com/rvben/rumdl/commit/e75ea671ca1488b29be87dcb71fab6f603ed4b3c))

### Fixed

- **md013**: don't reflow display math blocks or the prose written against their delimiters ([bda0cc5](https://github.com/rvben/rumdl/commit/bda0cc52df1139dda4be005920919b30a41cf11a), [c03c883](https://github.com/rvben/rumdl/commit/c03c88366a0da58df769465a533327bee247e9c5))
- **watch**: re-run when a config above the watched path changes ([d085756](https://github.com/rvben/rumdl/commit/d0857567c8ba2bb502441d2a082466b01db53bdc))
- **lsp**: stop caching a config that could not be resolved ([151f8e2](https://github.com/rvben/rumdl/commit/151f8e2aa85309c6b7ba349a3d588183d6092d2c))
- **lsp**: resolve to defaults when a file's config cannot be loaded ([76165f9](https://github.com/rvben/rumdl/commit/76165f96cb11f97851c72b2614e104febf0f3b4e))
- **lsp**: surface a broken user config instead of falling back to a parent ([0c315ea](https://github.com/rvben/rumdl/commit/0c315ea8f495b034d27edd2ba2a68d5ee3184460))
- **lsp**: resolve a discovered config the same way the CLI does ([a6724d2](https://github.com/rvben/rumdl/commit/a6724d2f573ed23f5510763db4882604fc473d6b))
- **md013**: wrap paragraphs before numbers that only look like list markers ([099a900](https://github.com/rvben/rumdl/commit/099a90058efe224a2ba544c512f28b7348419724))
- **md037,md052**: check emphasis and references inside table cells ([0e4859c](https://github.com/rvben/rumdl/commit/0e4859c2b57e645b9a303fdd3cc39cfc4a03db33))

## [0.2.43](https://github.com/rvben/rumdl/compare/v0.2.42...v0.2.43) - 2026-07-24

### Added

- **invisiblechars**: new rule MD084 for detecting invisible characters (#758) ([0a6354a](https://github.com/rvben/rumdl/commit/0a6354a7107d47a1c55c8fe5f26e7faafad996c0))

### Fixed

- **md084**: treat a zero width joiner between visible characters as presentation ([4fbb1cc](https://github.com/rvben/rumdl/commit/4fbb1cc1441ff3df6a9f8814271502fc3ad56add))
- **md084**: keep attached variation selectors in consecutive-character detection ([f4e9fd3](https://github.com/rvben/rumdl/commit/f4e9fd3c1ee21a514869fee3dc11a48c3d743b42))
- **md084**: don't flag variation selectors attached to a base character ([14941bb](https://github.com/rvben/rumdl/commit/14941bbbe4c4dd733b4b8c7356a542668a61d71b))

## [0.2.42](https://github.com/rvben/rumdl/compare/v0.2.41...v0.2.42) - 2026-07-24

### Added

- **mojibake**: new rule MD083 for mojibake detection (#753) ([552842b](https://github.com/rvben/rumdl/commit/552842bc70abf9a58317e1b47737321ff9b44e4c))

### Fixed

- **lint_context**: prevent panic when HTML tag window splits a UTF-8 char ([d14b252](https://github.com/rvben/rumdl/commit/d14b252671ec96cf7a2beea148a9a0f8c3341d4b))

## [0.2.41](https://github.com/rvben/rumdl/compare/v0.2.40...v0.2.41) - 2026-07-23

### Added

- **flavor**: add Hugo flavor and skip block attribute lists in blanks-around rules ([e6bb033](https://github.com/rvben/rumdl/commit/e6bb033813121b898784003e1af73df1b464e097))

### Fixed

- **md044**: recognize indented HTML comments so links and code escape the rule ([3d6191c](https://github.com/rvben/rumdl/commit/3d6191cb56366439bf7814e29463fcc157aaf5ac))
- **md013**: keep an attr list whole inside a wrapped span ([e06f03d](https://github.com/rvben/rumdl/commit/e06f03d515fc81054e3929b25d252020960a9c11))
- **md013**: keep a reference-style link whole inside a wrapped span ([de42709](https://github.com/rvben/rumdl/commit/de427094fece132be1dae78efcc0e524e7cad5cd))
- **md013**: wrap an over-long span whose whole content is another span ([f6c7c9c](https://github.com/rvben/rumdl/commit/f6c7c9c45ffe924c6ef429dd70197109a2a33296))

## [0.2.40](https://github.com/rvben/rumdl/compare/v0.2.39...v0.2.40) - 2026-07-22

### Fixed

- **md003**: consume the setext underline when converting a heading to ATX. Converting a setext heading left the underline behind, where a following blank line turned it into a thematic break, so `rumdl fmt` added a horizontal rule the document never had ([7363c34](https://github.com/rvben/rumdl/commit/7363c34e5adab8367eb41ad46feff87c2c2137bc))
- **md077**: stop scoping list items inside blockquotes, which made a lazy continuation line gain indentation on every pass so the formatter never converged ([58fb25b](https://github.com/rvben/rumdl/commit/58fb25b47777d1745ad4dd854f7bb47685bd354a))
- **reflow**: keep wiki links, shortcodes and math whole inside a wrapped span ([db12c2c](https://github.com/rvben/rumdl/commit/db12c2c5aa37b6dad600d8b4ff889b903cdf5571))
- **config**: honor the documented MD033 `table_allowed` alias, which silently dropped the configured value ([db2c204](https://github.com/rvben/rumdl/commit/db2c2048f4f6df06e6a38cf5c7896ef6d1e677df))
- **config**: stop reporting MD013's documented `semantic-link-understanding` alias as an unknown option ([1539a64](https://github.com/rvben/rumdl/commit/1539a64a54a419158586268dca97d87c264c1626))
- **parity**: make the markdownlint comparison harness actually run ([182763c](https://github.com/rvben/rumdl/commit/182763c47dec12b1ee2d73dabbeff148330d6f30))

### Documentation

- **md013**: document that `ignore-link-urls` affects reporting only. Reflow measures the markdown as written, matching prettier and mdformat ([c4f8bad](https://github.com/rvben/rumdl/commit/c4f8badab81b051eb16fadb0a5a53c7c2a7238f4))

## [0.2.39](https://github.com/rvben/rumdl/compare/v0.2.38...v0.2.39) - 2026-07-21

### Added

- **config**: expand ~ to the home directory in path settings ([70f91aa](https://github.com/rvben/rumdl/commit/70f91aaaf4e02a5374bef57ff1295ce802802450))

### Fixed

- **md013**: wrap over-long emphasis spans that contain nested markup ([ddc73f4](https://github.com/rvben/rumdl/commit/ddc73f49d494c21f28cec18f5cc196bfd4ba2f81))
- **discovery**: strip Windows verbatim prefix from canonicalized paths ([a85ab87](https://github.com/rvben/rumdl/commit/a85ab87f92d697cb82f5764c4ef8ed764c6a4c39))
- **discovery**: apply absolute exclude patterns during directory discovery ([0d20fc8](https://github.com/rvben/rumdl/commit/0d20fc8f11abe36e8838ab847c3d6fd2ea3046bd))

## [0.2.38](https://github.com/rvben/rumdl/compare/v0.2.37...v0.2.38) - 2026-07-21

### Added

- **md044**: add ignore-frontmatter-fields option ([b664e5a](https://github.com/rvben/rumdl/commit/b664e5ac776963b18a52fc9fb7cead8287530e10))
- **config**: warn when an inline enable cannot re-enable a config-disabled rule ([a74a923](https://github.com/rvben/rumdl/commit/a74a92322d556967f61a1dde86c0f9649fed89e0))

### Fixed

- **md044**: stop flagging proper names inside frontmatter file paths ([35649d9](https://github.com/rvben/rumdl/commit/35649d9baf4d9452fbf0c669137e6c98280af9f3))
- **md022**: stop panicking when one blank-line requirement is unlimited ([8a25eb2](https://github.com/rvben/rumdl/commit/8a25eb2c9d76df171475b69a1f11f455a9bfdc60))
- **config**: report unknown option keys in inline configure-file comments ([8f4c0ea](https://github.com/rvben/rumdl/commit/8f4c0ea63e732abc52da7786abbabc53984fdf5c))
- **config**: apply markdownlint-configure-file when the comment spans lines ([7a023a5](https://github.com/rvben/rumdl/commit/7a023a58079876674ca99f67b7f4e68c29472c8f))
- **config**: honor booleans and alias keys in markdownlint-configure-file (#745) ([acefc19](https://github.com/rvben/rumdl/commit/acefc195b64003b3c1deef1dc9ac4c81b43f8bfa))

## [0.2.37](https://github.com/rvben/rumdl/compare/v0.2.36...v0.2.37) - 2026-07-19

### Added

- **reflow**: add atomic_spans configuration and refactor inline wrapping (#742) ([aeabec1](https://github.com/rvben/rumdl/commit/aeabec1070d6f87baa7d2e817c75c86047d7ad2a))

### Changed

- **BREAKING**: the MD013 `emphasis-spans` option is renamed to `atomic-spans` (default `true`), with inverted meaning (`emphasis-spans = true` is now `atomic-spans = false`). Configs setting the old key should migrate; it is no longer recognized

### Fixed

- **reflow**: keep code spans atomic when wrapping would collapse whitespace ([d43618b](https://github.com/rvben/rumdl/commit/d43618ba07a231eab8cf0babe9d170a38fc38986))

## [0.2.36](https://github.com/rvben/rumdl/compare/v0.2.35...v0.2.36) - 2026-07-18

### Added

- **code-block-tools**: add shuck:format as a built-in shell formatter ([5b23261](https://github.com/rvben/rumdl/commit/5b232610a871755fd3900fe1b67f263b1fcd1474))

### Fixed

- **wasm**: stop double-converting already-character-based columns ([4178cdf](https://github.com/rvben/rumdl/commit/4178cdf8c0d64cba53340c17ce1dfa9a0ed9ff39))
- **tests**: resolve String addition compilation errors under Rust 1.96 (#737) ([38f36cf](https://github.com/rvben/rumdl/commit/38f36cf3dfb523f4ced6daf0b7e3f505018be713))

## [0.2.35](https://github.com/rvben/rumdl/compare/v0.2.34...v0.2.35) - 2026-07-17

### Added

- **cli**: honor --deny-config-warnings on the stdin path ([0f93ca5](https://github.com/rvben/rumdl/commit/0f93ca5187176e459bbbae4a43a8468983ae8176))
- **cli**: make --deny-config-warnings cover inline disable-comment rule names ([96d75f5](https://github.com/rvben/rumdl/commit/96d75f56b5f114983ec1163413d779f48a2ad8e7))
- **cli**: add --deny-config-warnings for config-file and CLI-flag problems ([5045daf](https://github.com/rvben/rumdl/commit/5045daf52e13d0e308740df7253177f24411a0e7))
- **reflow**: support breaking within emphasis spans ([2e8bded](https://github.com/rvben/rumdl/commit/2e8bded170f917ab00deef193aa5996a301c3bd4))

### Fixed

- **reflow**: preserve non-breaking spaces and the space before French double punctuation ([f66021f](https://github.com/rvben/rumdl/commit/f66021f067713fa28b481a457cb99b3dc7a7804b))
- **cli**: walk directory arguments even when file paths are also passed ([d058273](https://github.com/rvben/rumdl/commit/d058273dd177eb0d41059215c21cb1e598a3ab18))
- **lsp**: honor line anchors in goto-definition ([17a21e7](https://github.com/rvben/rumdl/commit/17a21e796f6f18ef1abf88e7b64d2a7f33647987))
- **md077**: attribute middle-level continuation lines to their own list item ([c73763b](https://github.com/rvben/rumdl/commit/c73763ba2e0149548703e8733346967e1eca1d28))

## [0.2.34](https://github.com/rvben/rumdl/compare/v0.2.33...v0.2.34) - 2026-07-14

### Added

- **code-block-tools**: restore shuck as a built-in shell linter ([da66447](https://github.com/rvben/rumdl/commit/da66447ae2bea9186c436039111bd161f3e95ba2))

### Performance

- **reflow**: probe inline math at the cursor instead of rescanning the suffix ([1e6ea3b](https://github.com/rvben/rumdl/commit/1e6ea3b5fada915dd2bde693af058a51afec501a))
- **reflow**: merge emphasis and code span extraction into a single cmark pass ([8e03537](https://github.com/rvben/rumdl/commit/8e035377b4971f04701cb4b0fefbbebf84844ddd))
- **reflow**: optimize MyST inline role parsing using pre-extracted code spans ([e966899](https://github.com/rvben/rumdl/commit/e966899cd377e41e54941949ae0f9c50afb89874))

## [0.2.33](https://github.com/rvben/rumdl/compare/v0.2.32...v0.2.33) - 2026-07-14

### Fixed

- **md044**: stop flagging proper names inside bare URLs ([5e9b51a](https://github.com/rvben/rumdl/commit/5e9b51a9936b9e009a332914951b1b89d91c4655))
- **md040**: recognize file-extension fence labels as known languages ([686ba20](https://github.com/rvben/rumdl/commit/686ba20b9bfa573cf6fdd66193a0736f3f50cbd0))
- **cli**: replace unhelpful panic message with an actionable one (#717) ([37ac880](https://github.com/rvben/rumdl/commit/37ac880b9804322dee3523e200592b3e4d82d524))
- **reflow**: re-search cached inline-math after a dollar sign ([a30a4f9](https://github.com/rvben/rumdl/commit/a30a4f97cd0328e60347e402b3332e2bf896741e))
- **reflow**: support multiple backticks and optimize code span parsing ([81944c5](https://github.com/rvben/rumdl/commit/81944c5addd6579b729f438c8768cedd55a2816d))
- **md013**: stop reflow from starting lines with block markers ([eebd18b](https://github.com/rvben/rumdl/commit/eebd18b751bfe880e5a16fab8544e07070f08de2))

### Performance

- **reflow**: implement cached match lookups to prevent quadratic suffix scanning ([1cc8d2b](https://github.com/rvben/rumdl/commit/1cc8d2bc6ea3b37848ab4253cb1059bc7e77b69e))

## [0.2.32](https://github.com/rvben/rumdl/compare/v0.2.31...v0.2.32) - 2026-07-13

### Fixed

- **md032**: stop flagging ordered lists nested in MkDocs admonitions ([80f896e](https://github.com/rvben/rumdl/commit/80f896e61d6e64afbce115b84b934a5e6325db54))
- **md013**: recognize sentence boundaries followed by footnote references ([04a8c78](https://github.com/rvben/rumdl/commit/04a8c78e53cbcf8c6aa0df5114f2f630e4a5b9ba))
- **md036,md023**: skip admonition and content tab bodies under MkDocs flavor ([e8d1421](https://github.com/rvben/rumdl/commit/e8d14213c6c2d726110c5acbe72f23b37aa61c0d))
- **md040**: recognize py and py3 as Python language aliases ([6e7f8bf](https://github.com/rvben/rumdl/commit/6e7f8bfc2a572e469f1eeef0e24de0a8cf8173d3))
- **md057**: anchor URL extraction so links cannot borrow a sibling's destination ([5a643ca](https://github.com/rvben/rumdl/commit/5a643ca46c781dc87ced08fec6fc6ebcf0128d71))

### Performance

- **reflow**: skip pulldown-cmark parses when a span kind cannot be present ([66d7f7b](https://github.com/rvben/rumdl/commit/66d7f7b412625f6efb7d5ede5be3e807efd7f26b))

## [0.2.31](https://github.com/rvben/rumdl/compare/v0.2.30...v0.2.31) - 2026-07-12

### Added

- **action**: install rumdl from GitHub Releases instead of pip ([7f69695](https://github.com/rvben/rumdl/commit/7f69695238e1ebffba75a82cf8336e777a965f4a))

### Performance

- **reflow**: optimize inline code mask calculation using pre-extracted spans ([27e5507](https://github.com/rvben/rumdl/commit/27e55072be01e075a8b6f72b7409c4b29c5f56e1))

## [0.2.30](https://github.com/rvben/rumdl/compare/v0.2.29...v0.2.30) - 2026-07-09

### Added

- **MD007**: clamp explicit fixed-style indent under ordered parents ([1f3a32d](https://github.com/rvben/rumdl/commit/1f3a32df48f8983fc49fafbc6d6a00743dda763b))

### Fixed

- **MD013**: measure reflow shift against the source content column, so blocks nested under a padded list marker keep their position ([54f1359](https://github.com/rvben/rumdl/commit/54f1359d1a147d1f260210cd160ec86de7de70dc))
- **lint-context**: keep lazy continuation lines in their list block ([a17f0af](https://github.com/rvben/rumdl/commit/a17f0af7b7d9c2ab71b7416472f05bb00f928d96))

## [0.2.29](https://github.com/rvben/rumdl/compare/v0.2.28...v0.2.29) - 2026-07-09

### Fixed

- **lint-context**: keep indented continuation lines when a different list type follows ([5dd3c3f](https://github.com/rvben/rumdl/commit/5dd3c3fcdfef353ce8f0aaf575e704ce3754d2fc))
- **MD013**: treat tabs and extra spaces after a list marker as marker padding ([f0f97a2](https://github.com/rvben/rumdl/commit/f0f97a29a3d768f8728d5650c63ccb1046cc279c))

## [0.2.28](https://github.com/rvben/rumdl/compare/v0.2.27...v0.2.28) - 2026-07-03

### Added

- **md043**: report each heading mismatch via sequence alignment ([d46dbef](https://github.com/rvben/rumdl/commit/d46dbef806dd627ca2a9eb0f5828c3adca543bd7))

### Fixed

- **lsp**: isolate rule panics from the document lint path ([020d4a2](https://github.com/rvben/rumdl/commit/020d4a26d5cf17a3ce2eee02ea47da39a8300ea5))
- prevent stack overflow on deeply nested blockquote markers ([1dd3ce5](https://github.com/rvben/rumdl/commit/1dd3ce584bf8b6e333db915cf29d0bff51f1b8e6))
- write fixes atomically and exit non-zero on unreadable files ([085d7fe](https://github.com/rvben/rumdl/commit/085d7fe4bd59954c0ecb0bd074d02c186468ac65))
- **per-file-ignores**: enforce centrally in the fix coordinator ([c4b9899](https://github.com/rvben/rumdl/commit/c4b9899bca2209230e435a1d8f08b819222d6f85))
- **fmt**: honor per-file-ignores on the stdin pipeline ([5b5e779](https://github.com/rvben/rumdl/commit/5b5e77935262d0e11a92cf44ec30250bf5fe2622))
- **fmt**: honor per-file-ignores in the fix pipeline ([cb2d7f7](https://github.com/rvben/rumdl/commit/cb2d7f7e950c0ff3fd89a3b8bcd143b1563ff5c4))
- **md043**: say 'pattern position' in unsatisfied-wildcard warnings ([9ffc105](https://github.com/rvben/rumdl/commit/9ffc105d1ba0ef0cbc81da300bc73034cd89b55b))

### Performance

- **md013**: drop the per-check heading lookup allocation ([f76a209](https://github.com/rvben/rumdl/commit/f76a2098b26a486108c7273a0ed3f804841cc67b))
- make semantic-line-break reflow iterative ([5692564](https://github.com/rvben/rumdl/commit/5692564408c8c06580c0ac591864425da8aefa34))
- **md077**: compute list-continuation ranges in linear time ([d36b017](https://github.com/rvben/rumdl/commit/d36b0173b203b064f4b07869c3433fe9b7875c52))

## [0.2.27](https://github.com/rvben/rumdl/compare/v0.2.26...v0.2.27) - 2026-06-30

### Fixed

- **MD077**: detect latent list markers past an unstable heading ([05d273e](https://github.com/rvben/rumdl/commit/05d273eae5636d400f97f7186eb6cabda140ecd3))
- **MD013**: keep reference-style links atomic when reflowing ([a991a71](https://github.com/rvben/rumdl/commit/a991a71c2b05a1f83cb95de95e4b96cf3c4227e8))

## [0.2.26](https://github.com/rvben/rumdl/compare/v0.2.25...v0.2.26) - 2026-06-29

### Added

- **wasi**: add wasi build feature, make target, and CI coverage ([8b9b027](https://github.com/rvben/rumdl/commit/8b9b0276563d23b7f13a9033c6f336b1e6667514))
- **lsp**: add enableSymbols setting to gate symbol providers ([b80f001](https://github.com/rvben/rumdl/commit/b80f001f11a7679a8c2f69631d1ab8df26e7eff9))

### Fixed

- **workspace-index**: make cache temp file names unique per write ([d3aa269](https://github.com/rvben/rumdl/commit/d3aa26901e38b1de1cd2d8649477bb61b82cbc61))
- allow building for WASI ([8d0b44a](https://github.com/rvben/rumdl/commit/8d0b44a9913a893b57bbdb211bc19da4c59c131f))
- **MD060**: preserve trailing blank lines and skip table-free content ([0223b30](https://github.com/rvben/rumdl/commit/0223b30bbf0ac9adde1bcadb5300460f6aa2d1c6))

## [0.2.25](https://github.com/rvben/rumdl/compare/v0.2.24...v0.2.25) - 2026-06-28

### Added

- **lsp**: document LSP settings and scope link-completion triggers ([18fae1b](https://github.com/rvben/rumdl/commit/18fae1b78744891dd0d26a6d44f5beb0c6d285b8))
- **MD013**: reflow lists with configured marker spacing (#692) ([b00b117](https://github.com/rvben/rumdl/commit/b00b1173b1b0eb0be934e0454824932bb707fc69))

### Fixed

- **MD052**: preserve author casing in undefined-reference messages ([6d1cb96](https://github.com/rvben/rumdl/commit/6d1cb9668dea356a06552df6c7232baf030397aa))
- **MD013**: preserve single-tilde strikethrough content during reflow (#701) ([a2387ce](https://github.com/rvben/rumdl/commit/a2387cefc01a7c3da8d899a2cc3dadde3bb6e87d))
- **rules**: resolve complex link handling in reflow and MD052 (#702) ([d57a61a](https://github.com/rvben/rumdl/commit/d57a61a098c53e9fde079ec0e911b8e5bdb2e12e))
- **rules**: prevent front-matter and skippable region leakage (#699) ([e09fa06](https://github.com/rvben/rumdl/commit/e09fa06e40088fa0814acff4407574a3928714c9))
- **MD007**: align nested lists to a widened parent's content column (#700) ([595cc4d](https://github.com/rvben/rumdl/commit/595cc4df7a0a8befa1bd17edcc489a40e104d2da))

## [0.2.24](https://github.com/rvben/rumdl/compare/v0.2.23...v0.2.24) - 2026-06-27

### Added

- **MD043**: report expected and actual headings at first mismatch (#696) ([57f0902](https://github.com/rvben/rumdl/commit/57f0902c64ca9aa19fbc31cb91cc773709eeae40)) - thanks @mkowen1
- **MD013**: add semantic-link-understanding to flag long-URL links in stern mode (#691) ([f17e3f7](https://github.com/rvben/rumdl/commit/f17e3f7188963960d31898b49eaf3124e171e4ff)) - thanks @chandlerc

### Fixed

- **MD013**: extend standalone-link reflow boundary to blockquotes ([74e79f6](https://github.com/rvben/rumdl/commit/74e79f6bae1c7b117d9cb643a3906e239df07fe2))
- **MD013**: treat standalone links as paragraph boundaries in reflow (#697) ([39ea2b2](https://github.com/rvben/rumdl/commit/39ea2b2f3fde7448985895b4833e4a72268811a1)) - thanks @chandlerc
- **MD013**: associate paragraph reflow fix with all violating lines (#698) ([f17be35](https://github.com/rvben/rumdl/commit/f17be35b983b8d7bb0dd2106a90495448f3b4907)) - thanks @chandlerc
- **fix-coordinator**: honor inline rumdl-configure-file overrides when applying fixes ([c347ab6](https://github.com/rvben/rumdl/commit/c347ab6edec337d13d1d3b76ef577d52fa73fcae))
- **MD013**: exempt standalone links with trailing punctuation and wrappers (#694) ([d7a3c2e](https://github.com/rvben/rumdl/commit/d7a3c2e15a2dff5e73c0cee59d9a653a3516fbb4)) - thanks @chandlerc
- **MD013**: keep the space after an inline code span before punctuation (#693) ([13745db](https://github.com/rvben/rumdl/commit/13745db0d1d2ac46a0bc9aa337ce6e98b9026276)) - thanks @chandlerc
- **lsp**: iterate formatting fixes to a fixpoint so one format pass converges (#695) ([78c42ad](https://github.com/rvben/rumdl/commit/78c42ade6dc3e16b3ef21b06999e915eda3aaf0d)) - thanks @chandlerc
- **MD028**: make blockquote-merge autofix opt-in by default ([cffadef](https://github.com/rvben/rumdl/commit/cffadefe5bbf32722f978be053a8838f1a43e2f0))
- **MD036**: make emphasis-to-heading autofix opt-in by default ([9b145a9](https://github.com/rvben/rumdl/commit/9b145a9b55a857497f04276db1a38f22855081f6))
- **MD007**: scope fence-opening exception to backtick/tilde fences ([2a3a554](https://github.com/rvben/rumdl/commit/2a3a554fa6bc866dfaf1e89adaec0fcfa0a05684))
- **MD007**: keep nested lists nested under a fence-opening list item ([59f987e](https://github.com/rvben/rumdl/commit/59f987e1d59d6208afa31c45f4b2319be2545303)) - thanks @chandlerc

## [0.2.23](https://github.com/rvben/rumdl/compare/v0.2.22...v0.2.23) - 2026-06-25

### Added

- **rules**: add MD082 to require content between headings ([e5592ae](https://github.com/rvben/rumdl/commit/e5592aeb52ffec6473a3814e8e0955f58ebe67e1))

### Fixed

- **lint-context**: attach list items whose marker line opens a code fence ([95898f4](https://github.com/rvben/rumdl/commit/95898f49d3ca34ddfe33dbabe5db95c69d6adfc2))
- **parser**: parse reference-definition titles on a continuation line ([fb02b52](https://github.com/rvben/rumdl/commit/fb02b5210be7529b615f3e4a05d406db3929ec34))
- **cli**: make per-file exclude notice verbose-only ([2923e27](https://github.com/rvben/rumdl/commit/2923e27cdd2e22a02e41533dfb71d10d7b26b7a9))

## [0.2.22](https://github.com/rvben/rumdl/compare/v0.2.21...v0.2.22) - 2026-06-24

### Added

- **md077**: add opt-in style = "aligned" for continuation indent ([14eebe1](https://github.com/rvben/rumdl/commit/14eebe1c6181fe8b9c40e7fb9219014b78bf324e))

### Fixed

- **md040**: keep blockquote fences valid when adding default language ([eab51f6](https://github.com/rvben/rumdl/commit/eab51f6b8c7902aeedef397285a862a7242d5241))
- **md013**: keep blockquote markers when reflowing a blockquote nested in a list item ([f601c8c](https://github.com/rvben/rumdl/commit/f601c8cd416791d7ee728fa3ec6676babe96067b))

## [0.2.21](https://github.com/rvben/rumdl/compare/v0.2.20...v0.2.21) - 2026-06-23

### Fixed

- **emphasis**: align MD049 and MD037 with CommonMark flanking (#681) ([d1b9968](https://github.com/rvben/rumdl/commit/d1b996823604470b755b7ac7b3a11f0f464a6c91))
- **ci**: bump pinned Rust toolchain to 1.96.0 to unblock mise tool install ([b2afd76](https://github.com/rvben/rumdl/commit/b2afd763e67e86f8917a1f4b52f7c69e075ec318))

## [0.2.20](https://github.com/rvben/rumdl/compare/v0.2.19...v0.2.20) - 2026-06-19

### Fixed

- **cli**: redirect removed --list-rules to the canonical commands ([7a3842d](https://github.com/rvben/rumdl/commit/7a3842d2f58d305e5bbd81e6f2cea3b996c4f410))
- **parser**: correct code-region detection for comments and JSX fences ([17f975c](https://github.com/rvben/rumdl/commit/17f975ced497177f798ea4d23ba209a7e8bcd223))

## [0.2.19](https://github.com/rvben/rumdl/compare/v0.2.18...v0.2.19) - 2026-06-18

### Added

- **md013**: add code-spans option to exempt unbreakable inline code ([78896f5](https://github.com/rvben/rumdl/commit/78896f5f21892eabf64a759b21c16019d374028d))
- **lsp**: document and workspace symbols for headings ([2cef95b](https://github.com/rvben/rumdl/commit/2cef95bfe4dac0194c961506747314bd93ff72df))

### Fixed

- **parser**: recognize reference definitions inside blockquotes ([82f4567](https://github.com/rvben/rumdl/commit/82f45677951cec1a40f479e3cafbbba9e5339be3))
- **md034**: don't flag reference definitions inside blockquotes ([faf0fa4](https://github.com/rvben/rumdl/commit/faf0fa4dbbe797e9736789d4f9cfa6c7c6c6502f))
- **md013**: reflow list items inside blockquotes ([362b5a6](https://github.com/rvben/rumdl/commit/362b5a657b30418344485da08666aa59a8db27d1))

## [0.2.18](https://github.com/rvben/rumdl/compare/v0.2.17...v0.2.18) - 2026-06-16

### Fixed

- **md013**: preserve MyST directives and roles during reflow ([a31a602](https://github.com/rvben/rumdl/commit/a31a602e26e0b0b074f0fa90a80b66513fc7fc72))
- **positions**: char-based marker columns in MD018, MD029, MD069 ([97212f3](https://github.com/rvben/rumdl/commit/97212f34172cb8c8fa60d4e1665f5a0e1323f918))
- **positions**: address review - MD037 filter, boundary-safe parser conversions, MD063 column ([6fd43f7](https://github.com/rvben/rumdl/commit/6fd43f76c12b9db4776000f974131c6b8e734275))
- **positions**: char-based end column in MD070; document the column convention ([039a334](https://github.com/rvben/rumdl/commit/039a33485f03fe8e819183490adb95290fb89055))
- **positions**: use character-based end columns across remaining rules ([efc29da](https://github.com/rvben/rumdl/commit/efc29da2b10c8eba28118500d9617c194bf3d322))
- **positions**: report character-based columns in inline-content rules ([e7fd2ee](https://github.com/rvben/rumdl/commit/e7fd2eea9ef1413b54327c44a64df14577ae6958))
- **positions**: make shared column helpers character-based ([5ca4814](https://github.com/rvben/rumdl/commit/5ca48141750b3b067817d34a6b3aa63221b603c4))
- **md057**: report character-based columns for non-ASCII lines ([d8d07eb](https://github.com/rvben/rumdl/commit/d8d07eb4d86e2d7226ef47849d441262ace5d3db))

## [0.2.17](https://github.com/rvben/rumdl/compare/v0.2.16...v0.2.17) - 2026-06-15

### Fixed

- **md077**: skip footnote definition bodies in list continuation check (#669) ([388b63f](https://github.com/rvben/rumdl/commit/388b63f939fbea45b53b02d6d892360f9c710b17)) - thanks @vEnhance
- **lsp**: offer quick fixes across a diagnostic's full line span ([c533b75](https://github.com/rvben/rumdl/commit/c533b75b3a1be33ae170524d422292687282fbbd))

## [0.2.16](https://github.com/rvben/rumdl/compare/v0.2.15...v0.2.16) - 2026-06-13

### Added

- **config**: expand environment variables in extends paths ([ee98810](https://github.com/rvben/rumdl/commit/ee9881050dedaa2dc4235583dd71a0077a4382cf))

## [0.2.15](https://github.com/rvben/rumdl/compare/v0.2.14...v0.2.15) - 2026-06-12

### Fixed

- **md038**: keep whitespace-only code spans verbatim ([afe5b43](https://github.com/rvben/rumdl/commit/afe5b43022bab4bb19bc44184cd4b040567de592))

## [0.2.14](https://github.com/rvben/rumdl/compare/v0.2.13...v0.2.14) - 2026-06-11

### Added

- **release**: publish an alpine container image flavour ([10fc739](https://github.com/rvben/rumdl/commit/10fc7398d1dc450e110c622b2f1d0f7802af02b2))

### Fixed

- **discovery**: honor config include patterns with non-standard extensions ([4436dd7](https://github.com/rvben/rumdl/commit/4436dd773f2803afb5026f3a72f8f54304c6a5fe))

## [0.2.13](https://github.com/rvben/rumdl/compare/v0.2.12...v0.2.13) - 2026-06-11

### Added

- **release**: publish multi-arch container image to ghcr.io ([2e3d70b](https://github.com/rvben/rumdl/commit/2e3d70bc2c3d2f23612dff9e4cddbb7f6fb15477))
- **MD072**: add required-keys option to enforce frontmatter key presence ([7e8c78f](https://github.com/rvben/rumdl/commit/7e8c78f2c6ef104f1d7a748afcc840bc5ce5b237))
- **config**: file-precise provenance in rumdl config output ([f401004](https://github.com/rvben/rumdl/commit/f4010049b7112e75f456221b0626829cb15b2090))

### Fixed

- **config**: probe the working directory for project config even when it is $HOME ([b49a2f8](https://github.com/rvben/rumdl/commit/b49a2f8507020956ee3d12153d022e9d5017787b))

## [0.2.12](https://github.com/rvben/rumdl/compare/v0.2.11...v0.2.12) - 2026-06-10

### Fixed

- **discovery**: normalize path_relative_to output to forward slashes on Windows ([36c8fd9](https://github.com/rvben/rumdl/commit/36c8fd9aebfb9b8e30e1768e4e6dc60893fb6054))
- **lsp**: apply document fixes through the FixCoordinator ([a5c5da1](https://github.com/rvben/rumdl/commit/a5c5da16f749b6fa0da67d3a4c02c788bf2cb2f7))
- **stdin**: lint stdin through the shared engine ([065c4d2](https://github.com/rvben/rumdl/commit/065c4d2bdf3e438b44e580da84f94d99a2f8b2e8))

## [0.2.11](https://github.com/rvben/rumdl/compare/v0.2.10...v0.2.11) - 2026-06-10

### Fixed

- **lsp**: rebuild and prune workspace index when configuration changes ([9ca9049](https://github.com/rvben/rumdl/commit/9ca9049b8f5507054b7f522f843a95ccf545e35b))
- **lsp**: align workspace file discovery with CLI semantics ([7a5d6aa](https://github.com/rvben/rumdl/commit/7a5d6aab8187d0b2007acfb60f9f97a647a3e781))

## [0.2.10](https://github.com/rvben/rumdl/compare/v0.2.9...v0.2.10) - 2026-06-08

### Added

- **config**: warn when multiple rumdl configs shadow each other in a directory ([49cd393](https://github.com/rvben/rumdl/commit/49cd393105e7eb1972f25d326c7b941817226c3a))

### Fixed

- **config**: apply inline --config overrides to subdirectory config groups ([45800e8](https://github.com/rvben/rumdl/commit/45800e8064fc3c90792a60526327b9f0c0f11126))
- **config**: anchor multi-path config discovery at the common ancestor of the target paths ([5b0d3c7](https://github.com/rvben/rumdl/commit/5b0d3c7de87399bf2be465cd49027f2e0d74b2a6))
- **config**: discover global config from cwd for multi-path runs (#660) ([3c28327](https://github.com/rvben/rumdl/commit/3c283270f6c85fb84976bef077b126e9c7d294a0))
- **config**: show shadowed-config warning paths relative to their directory ([37358a1](https://github.com/rvben/rumdl/commit/37358a1e94826fe4ae0622cbafc238578f1c51ab))

Thanks to [@darwin](https://github.com/darwin) for reporting and contributing the initial fix for multi-path config discovery in [#660](https://github.com/rvben/rumdl/pull/660).

## [0.2.9](https://github.com/rvben/rumdl/compare/v0.2.8...v0.2.9) - 2026-06-06

### Added

- **md030**: align ordered list text to a column with ol-align-column (#658) ([221cdaa](https://github.com/rvben/rumdl/commit/221cdaabfb0de54151b496d7ae867193eddcd6a5)) - thanks @chandlerc

### Fixed

- **md022**: keep the blanks-around-headings fix idempotent when a heading sits between a list and a list marker
- **md030**: reject out-of-range ol-align-column values ([3620545](https://github.com/rvben/rumdl/commit/3620545e4eb73fc364562c1b1e4f578882d2daa5))
- **md030**: keep nested content attached when a marker widens (#657) ([3bcc4c4](https://github.com/rvben/rumdl/commit/3bcc4c4ad109ef9d741d694b2eaa1a0944f02053)) - thanks @chandlerc

## [0.2.8](https://github.com/rvben/rumdl/compare/v0.2.7...v0.2.8) - 2026-06-05

### Added

- **code-block-tools**: add deno fmt as a built-in formatter ([755b086](https://github.com/rvben/rumdl/commit/755b086982ce01032415d492952dc98925d51b0a))
- **junit**: report passing files, not just failures ([dc8a964](https://github.com/rvben/rumdl/commit/dc8a9645aa941372b3cc79d4773a8a2842d7728d))
- **code-block-tools**: generate built-in tools docs table from the registry ([fe9d52c](https://github.com/rvben/rumdl/commit/fe9d52c214bb8fdcf92dc3df1f7e3ac1144d7785))

### Fixed

- **code-block-tools**: drop rubocop (not usable as a generic code-block linter) ([fa7fa83](https://github.com/rvben/rumdl/commit/fa7fa8332326206fced97b518ee61bf972288d9f))
- **code-block-tools**: correct and drop built-ins after verifying real binaries ([9106da9](https://github.com/rvben/rumdl/commit/9106da9d3f7b97cdf41dbc708e826827d73424b9))
- **code-block-tools**: correct shellcheck invocation, drop unworkable eslint ([415fab0](https://github.com/rvben/rumdl/commit/415fab08617fea16e9986694b2fe98b76ee2171f))
- **MD026**: make trailing-punctuation removal idempotent ([3dfeb83](https://github.com/rvben/rumdl/commit/3dfeb838f115020e5595759c489a56ebd62b106c))
- **config**: bound project config discovery at the home directory ([0cdf3b7](https://github.com/rvben/rumdl/commit/0cdf3b72a6d2f6bababe4ec6f6605d183848f1ad))
- **tables**: use real line terminator for byte offsets in table detection ([751b158](https://github.com/rvben/rumdl/commit/751b158c74b67682cc9de2023adfd7c82ad3e562))

### Removed

- **code-block-tools**: removed built-in tools that do not work over stdin (the model code-block tools use), after verifying each against its real binary: `eslint` and `rubocop` (need a project config; produce errors/noise otherwise, and rubocop's autocorrect corrupts the block over stdin), `shuck` (the released CLI has no `check -` stdin support), and `zig-fmt` / `dart-format` (stdin unverifiable). Each can still be configured as a custom tool.

## [0.2.7](https://github.com/rvben/rumdl/compare/v0.2.6...v0.2.7) - 2026-06-03

### Fixed

- **MD077**: normalize over-indented loose list continuation ([6b9fcee](https://github.com/rvben/rumdl/commit/6b9fcee51851c3dd3397b0a45df1dcdc5f2cb555))

## [0.2.6](https://github.com/rvben/rumdl/compare/v0.2.5...v0.2.6) - 2026-06-03

### Fixed

- **MD062**: treat a lone quote in a link destination as part of the URL ([b3aea98](https://github.com/rvben/rumdl/commit/b3aea98538328ac237ed0aee1bb8b5e5f1bbd352))
- **config**: stop directory config discovery at the canonical project root ([ef9f3f6](https://github.com/rvben/rumdl/commit/ef9f3f618febea769004a2e3d0c1d42ff05bb31c))
- **config**: match root config by canonical path in per-directory resolution ([4442a9f](https://github.com/rvben/rumdl/commit/4442a9fe86c771d09f317df40765b3e2c327d0a8))
- **output**: relativize the verbose 'Processing file' path on Windows ([35986d6](https://github.com/rvben/rumdl/commit/35986d6c51e1f4f55c87ea4a91988da03c0a180d))
- **output**: normalize remaining displayed paths to forward slashes on Windows ([dbfb3ef](https://github.com/rvben/rumdl/commit/dbfb3ef35c25256b9320240042c9fc9dc7685afa))
- **output**: use forward slashes in displayed paths on Windows ([7049c01](https://github.com/rvben/rumdl/commit/7049c013c4c2476eccce56777c5a1c63b4dfce21))
- **MD049,MD037**: Preserve inline code inside emphasis during auto-fix (#652) ([a1b1055](https://github.com/rvben/rumdl/commit/a1b1055af11a96b9ea3db1d074cf2ae373266975))

## [0.2.5](https://github.com/rvben/rumdl/compare/v0.2.4...v0.2.5) - 2026-06-02

### Added

- **lsp**: resolve buffer-file links and extend hover previews ([94e088a](https://github.com/rvben/rumdl/commit/94e088a10b662ad611f2c0e2c80f32efce1e99af))

### Fixed

- **md034**: don't flag URLs in JSX component attributes (MDX) ([5ed2c5d](https://github.com/rvben/rumdl/commit/5ed2c5d030eb88ef406a0647fde8da5d0e5451f8))
- **md013**: avoid byte-slice underflow on all-emphasis lines ([ad5647a](https://github.com/rvben/rumdl/commit/ad5647a3d90a74ce269c89a0fdae4dcb2420febe))
- **fix-utils**: reject non-char-boundary ranges in validate_fix_range too ([9d07c16](https://github.com/rvben/rumdl/commit/9d07c16ea47f9be78c6e542107bbb064e10464fe))
- **md072**: span quoted keys fully in unsorted-key diagnostics ([8aa9140](https://github.com/rvben/rumdl/commit/8aa9140f3672433633577a07bf31d0a80875e0ec))
- **config**: don't create phantom rule entries for unconvertible values ([4b21cb0](https://github.com/rvben/rumdl/commit/4b21cb00a6f3310886d72a8aa8380664326ca3db))
- **md004**: guard empty marker in count_marker_prevalence too ([5584c23](https://github.com/rvben/rumdl/commit/5584c23c54c218e5c8b3ae9f72f6baf0067f656d))
- **config**: keep pyproject [tool.rumdl] with only cache=true set ([774a1b3](https://github.com/rvben/rumdl/commit/774a1b3d1d507cbcc1f9c0e4d18e8e2dec845bd8))
- **wasm**: cover AzureDevOps and MyST flavors in round-trip test ([58f8d0d](https://github.com/rvben/rumdl/commit/58f8d0dda6dabd00e09915fbe0e3ce7c428bf9e6))
- **config**: tighten pyproject rumdl-section detection ([b8a5966](https://github.com/rvben/rumdl/commit/b8a59669ad8efe3c396c48e8501646b8cae0931f))
- **config**: keep pyproject [tool.rumdl] with only scalar globals ([7da87d7](https://github.com/rvben/rumdl/commit/7da87d7f0052d2c44468c9ab54346add1c6037e6))
- **md078,md079**: declare Unfixable to match fix() returning Err ([d1d838a](https://github.com/rvben/rumdl/commit/d1d838ac7697acc733ed35710b20dc0d8adfc07b))
- **config**: skip unconvertible markdownlint values instead of exiting ([9bfc296](https://github.com/rvben/rumdl/commit/9bfc2960b7accd4e20d684f7da6d5f330449fd33))
- **md004**: guard against empty list marker instead of unwrapping ([a73d0bf](https://github.com/rvben/rumdl/commit/a73d0bf2935df20d7f99bcf977a2a4d3f40acd57))
- **check**: emit cross-file diagnostics in a stable path order ([8eb5027](https://github.com/rvben/rumdl/commit/8eb5027e6c38922a2db6e838eda0caf996600bf0))
- **md063**: preserve URLs with nested parens and image alt text ([ba68a84](https://github.com/rvben/rumdl/commit/ba68a848f81ffe34fbf48d935cd91956bc9e6917))
- **md057**: only treat bare .com domains as external, not relative paths ([a0f8a86](https://github.com/rvben/rumdl/commit/a0f8a86f6211235dd18dc65b0dbd6d2ade6c6b61))
- **md046**: no trailing spaces on blank lines and tighter list detection ([eceb1d6](https://github.com/rvben/rumdl/commit/eceb1d674ce08562b074ecaf7f98a32d2bfa4838))
- **md072**: preserve trailing newline and sort quoted keys by content ([73f80cf](https://github.com/rvben/rumdl/commit/73f80cf111d5741c9f6b3623c04f6215a79b267a))
- **fix-utils**: reject fix ranges that split UTF-8 codepoints ([1ded124](https://github.com/rvben/rumdl/commit/1ded1242c4b3696375a00602a0aab4ed024ae717))
- **md033**: avoid non-char-boundary panic on multi-byte whitespace in tags ([5dfbec7](https://github.com/rvben/rumdl/commit/5dfbec778592aeeb35ef6a881a185cd16adfe8eb))

### Performance

- **md037**: use cached HTML-comment lookup in the warning filter ([e5dcf91](https://github.com/rvben/rumdl/commit/e5dcf91f320c0819f250ef740aca35237dfad478))
- **lint-context**: cache math byte ranges for is_in_math_context ([33ff165](https://github.com/rvben/rumdl/commit/33ff165fdfd91271bcce574c589af2ca826fc4f2))
- **md057**: index lines via raw_lines() instead of lines().nth() ([251e8ff](https://github.com/rvben/rumdl/commit/251e8ff4751e38146ac6f79ea46f2c15ac2850c1))
- **md032**: compare blockquote prefixes as &str without allocating ([c4f37d6](https://github.com/rvben/rumdl/commit/c4f37d6f31f911fd9243bcc226932834a15f7ad3))
- **lint-context**: skip kramdown masking when there are no extension lines ([29378b2](https://github.com/rvben/rumdl/commit/29378b29df3f48453202d16ea3f3621d22601151))
- **rules**: use LazyLock regexes instead of the mutex-backed cache ([f757bae](https://github.com/rvben/rumdl/commit/f757bae2cdc8a38c4d42bd1571417060fe5055ab))
- **workspace**: clear reverse deps via the file's own links ([f28a27d](https://github.com/rvben/rumdl/commit/f28a27d39f89c39ff720a8cc6f47d4085fd8183b))
- **lint-context**: precompute math-block closer lookahead ([be6796a](https://github.com/rvben/rumdl/commit/be6796a083e7f019fe5b7326f146ddf58d873501))
- **lint-context**: make is_in_list_block/is_in_table_block O(1) ([9dc96a4](https://github.com/rvben/rumdl/commit/9dc96a400b008a771934c87c366626e860821c77))
- **reflow**: scan is_horizontal_rule without allocating a Vec<char> ([9664d22](https://github.com/rvben/rumdl/commit/9664d220165cd142368707549c7d24b73e393ce5))
- **reflow**: hoist char collection out of is_sentence_boundary ([457cbad](https://github.com/rvben/rumdl/commit/457cbad169e84747d1d66089ab66d1c04ae5626d))

## [0.2.4](https://github.com/rvben/rumdl/compare/v0.2.3...v0.2.4) - 2026-05-29

### Fixed

- **md060**: apply aligned-delimiter when a table auto-compacts past max-width ([663f4ba](https://github.com/rvben/rumdl/commit/663f4babbb24102bd80924c2d31c9bd7005c61e7))
- **md034**: don't flag URL arguments of MyST colon directives ([d55ed20](https://github.com/rvben/rumdl/commit/d55ed20eab6a5b7d17f53976af53c019e4d3b0c1))
- **embedded**: gate markdown code block formatting behind code-block-tools opt-in ([bd23ad1](https://github.com/rvben/rumdl/commit/bd23ad15e02499100f9d76ed24e9aae16b8750b6))
- **md046**: treat MyST directive body as directive, not indented code block ([060bae2](https://github.com/rvben/rumdl/commit/060bae2292c7e25805abc1d86de709252c607641))

## [0.2.3](https://github.com/rvben/rumdl/compare/v0.2.2...v0.2.3) - 2026-05-27

### Fixed

- **code-block-tools**: pipe newline-terminated content to external tools ([497d892](https://github.com/rvben/rumdl/commit/497d89227f2307cf1f29095cf9024ed2dd878f3d))

## [0.2.2](https://github.com/rvben/rumdl/compare/v0.2.1...v0.2.2) - 2026-05-26

### Fixed

- **md081**: treat unset and 0 as distinct emphasis thresholds ([ca992bd](https://github.com/rvben/rumdl/commit/ca992bd8fa0116024a9dd084b403df7f0edf4aa8))

## [0.2.1](https://github.com/rvben/rumdl/compare/v0.2.0...v0.2.1) - 2026-05-26

### Added

- **md081**: add no-excessive-emphasis rule ([7e9ac64](https://github.com/rvben/rumdl/commit/7e9ac64cab270b59b4bdaf70595fa32a28ffac32))

## [0.2.0](https://github.com/rvben/rumdl/compare/v0.1.96...v0.2.0) - 2026-05-22

### Added

- **lsp**: improve link completion ranking, ignores, and absolute paths ([0ac911e](https://github.com/rvben/rumdl/commit/0ac911ec4836803b57ddebf289f75d83fab31ac4))
- **flavor**: add support for MyST (Markedly Structured Text) (#637) ([3455840](https://github.com/rvben/rumdl/commit/3455840e1424961128cbfaddcd929f43eb60fda7))

### Fixed

- **md007**: close ordered-ancestor exemption leak across deeper nested quotes ([0fa6180](https://github.com/rvben/rumdl/commit/0fa61809228b8f3b9d6708a9f86d3943415f7018))
- **md007**: flag misindented top-level unordered list items ([f277892](https://github.com/rvben/rumdl/commit/f277892545500e5fddf839e41a0a2341cc18fd7d))
- **md007**: apply ordered-ancestor exemption only to genuinely nested sublists (#638) ([4c96cf7](https://github.com/rvben/rumdl/commit/4c96cf701b183c3842753aad5646e500b45b44d3))
- **md013**: reflow list-item prose in normalize mode without false length warnings (#639) ([0816967](https://github.com/rvben/rumdl/commit/08169672b6039a44bd57fab8f56bc1f9bd1c7a3c))
- **cross-file**: honor inline-disable and per-file-ignores on lint-cache fast path ([05c77e4](https://github.com/rvben/rumdl/commit/05c77e4f4b4003c3e62aec0ef7d0ec354fa87acf))

## [0.1.96](https://github.com/rvben/rumdl/compare/v0.1.95...v0.1.96) - 2026-05-21

### Fixed

- **md073**: protect code-span contents from link/image stripping ([530e41d](https://github.com/rvben/rumdl/commit/530e41d61c5d34dcb517fa677816c69e5c2ea884))
- **md073**: preserve inline code spans and emphasis in generated TOC entries (#634) ([897c76a](https://github.com/rvben/rumdl/commit/897c76a8fb48395dabde8030fffc02cc22b0d0e7))
- **md057**: handle trailing-slash directory links that include a fragment or query ([539a6d0](https://github.com/rvben/rumdl/commit/539a6d087b332e097abc85cce56ea478840184cc))
- **md057**: eliminate duplicate warnings for broken relative links and accept existing directory targets (#631, #632) ([6a37ada](https://github.com/rvben/rumdl/commit/6a37ada04337079f08e656087c6d681a78181d46))

## [0.1.95](https://github.com/rvben/rumdl/compare/v0.1.94...v0.1.95) - 2026-05-19

### Added

- **md010**: add code_blocks config option, consistent code-block handling (#630) ([b98ca52](https://github.com/rvben/rumdl/commit/b98ca52b73cecd923c03ce98f505a5afefe20435))
- **md010**: add code_blocks config option (default false) ([2c95e17](https://github.com/rvben/rumdl/commit/2c95e1786a1aaf63af8c767f57b469c146982ae7))

### Fixed

- **md010**: treat fenced and indented code blocks consistently (#630) ([435df34](https://github.com/rvben/rumdl/commit/435df34db542402a2e2f07db12308391bf41a032))

## [0.1.94](https://github.com/rvben/rumdl/compare/v0.1.93...v0.1.94) - 2026-05-18

### Added

- **md080**: add heading-anchor-collision rule ([df9146d](https://github.com/rvben/rumdl/commit/df9146d808ee1069958fe8c272ad8dac0079f1c3))

### Fixed

- **docs**: match unwrapped 'N lint rules' counts in guard ([8a768bf](https://github.com/rvben/rumdl/commit/8a768bf6922a0db4d5ec94737864de25b2f483cc))
- **docs**: make rule-count guard fail on unwrapped counts ([07226b8](https://github.com/rvben/rumdl/commit/07226b88e4b16064c47f79af7757c65c5eea4518))
- **md049**: neutralize inline-code dollars before math filtering ([28a73dd](https://github.com/rvben/rumdl/commit/28a73dd2516dda07a6204159a8808b52f86cd19c))
- **md049,md080**: code-block-aware math filter; mark MD080 unfixable ([49e1150](https://github.com/rvben/rumdl/commit/49e1150c87a96928a8f884bdbf828794d21ee37c))
- **math**: drop unmatched line-start $$ opener instead of swallowing document ([f02f63f](https://github.com/rvben/rumdl/commit/f02f63f65c0bc22f0ff8912bf162b3c34a6c3318))
- **math**: unify $$ math model across rules and make MD049 byte-accurate ([bf05e5c](https://github.com/rvben/rumdl/commit/bf05e5cde555df213f3d6c53112502666f7e9661))
- **math**: align line map with byte model for multi-pair dollar lines ([1a21816](https://github.com/rvben/rumdl/commit/1a218163cbc27fbebd6044995f79a5a6d541aeda))
- align math line map with byte model; run heading rules for blockquote-only docs ([444482b](https://github.com/rvben/rumdl/commit/444482b04b7b92532df00a009c379ee1cb5a0dea))
- **md080**: mirror MD051 anchor model instead of per-rule HTML guards ([e38730d](https://github.com/rvben/rumdl/commit/e38730d169058b128d4d4a4adabfb6cf1f7e7965))
- **md080**: allow markdown-enabled HTML blocks through the skip ([7d48cb7](https://github.com/rvben/rumdl/commit/7d48cb7d4c7edb5203e61d33e6ab333510470c0d))
- **md080**: skip blockquote headings inside HTML blocks ([334d301](https://github.com/rvben/rumdl/commit/334d3010e7a2588106346beca932402f610a821c))
- **md080**: address codex review findings ([cb5acc3](https://github.com/rvben/rumdl/commit/cb5acc3d8b0446f9528868c13b71ea9cdd54e647))
- **math**: close line-level math state at the fence, ignore prose $$ ([540b624](https://github.com/rvben/rumdl/commit/540b624ca39cded5085f4c1f421df72529914870))
- **math**: require line-start opener for $$ display blocks ([89e1a60](https://github.com/rvben/rumdl/commit/89e1a60f766971b7964889ba5defe72b772bac00))
- **math**: close $$ display blocks when fence shares a line with content ([f839492](https://github.com/rvben/rumdl/commit/f839492a34157fef1bb5ac80688209aea410d0b9))

### Performance

- **md049**: binary-search merged math ranges for membership ([feafbf8](https://github.com/rvben/rumdl/commit/feafbf8c9c7974399967ec6bc787d31a47f1a761))
- **md049**: precompute math ranges once instead of per span ([00d3a83](https://github.com/rvben/rumdl/commit/00d3a83e16c89bb694947b9c6035b75a33d6005f))

## [0.1.93](https://github.com/rvben/rumdl/compare/v0.1.92...v0.1.93) - 2026-05-15

### Added

- **quarto**: add MD078 missing-chunk-labels and MD079 chunk-label-spaces ([818cba4](https://github.com/rvben/rumdl/commit/818cba4df79cae1e339d976faba08ab15ef16db7))

### Fixed

- **md079**: flag whitespace in quoted positional chunk labels ([ea069c5](https://github.com/rvben/rumdl/commit/ea069c5023dcbca9ff683b259f37eaf4ac8a31bc))
- **quarto**: harden chunk header parser against codex review findings ([9ee8e28](https://github.com/rvben/rumdl/commit/9ee8e2892dfed842c8688f35e535b9c953093e1e))
- **test**: drive pipeline idempotency tests through real fix coordinator ([5f9fdb9](https://github.com/rvben/rumdl/commit/5f9fdb9efd818611ba75034ba5ed8f9b5d781931))
- **test**: remove redundant default on MD077 unit struct ([6b383b0](https://github.com/rvben/rumdl/commit/6b383b0a46be1ddbc1a9311b3323486265c75e6e))

## [0.1.92](https://github.com/rvben/rumdl/compare/v0.1.91...v0.1.92) - 2026-05-14

### Added

- **config**: accept [rules.X] wrapper as alias for [X] ([229ff7d](https://github.com/rvben/rumdl/commit/229ff7de14afa950991f42265860fc1da54ef6c8))

### Fixed

- **md060**: accept single-space empty cells in compact style ([9518a81](https://github.com/rvben/rumdl/commit/9518a815f272822dd0e208f87c81c001e90689e8))

## [0.1.91](https://github.com/rvben/rumdl/compare/v0.1.90...v0.1.91) - 2026-05-07

### Fixed

- **cache**: stabilize `hash_config` across identical config loads, eliminating spurious "configuration hash changed" cache misses caused by `HashMap` iteration order (#622, fixes #621) ([f46be05](https://github.com/rvben/rumdl/commit/f46be05814e3241f82cc67c2fd40343d2506d379)) — thanks @mattiasgronlund
- **ci**: branch off upstream master in sync-schemastore ([787a7ea](https://github.com/rvben/rumdl/commit/787a7eaf003f29a843f8ffc38128612c2919245a))

## [0.1.90](https://github.com/rvben/rumdl/compare/v0.1.89...v0.1.90) - 2026-05-06

### Added

- **cache**: add structured cache miss reasons for verbose mode (#618) ([5c4f418](https://github.com/rvben/rumdl/commit/5c4f418a4de7d43d7bc6fae650ab77e75ccd312e))

### Fixed

- **cli**: allow --profile output in --silent mode (#619) ([d9cde4d](https://github.com/rvben/rumdl/commit/d9cde4d6f3f02f2b3b5184f36c63a91ee30664a1))

### Performance

- **cache**: warm cache profiling path with concurrent-safe writes (#616) ([5c2a00b](https://github.com/rvben/rumdl/commit/5c2a00b0deb43a883949857a5715a7f3132ed756))
- **discovery**: precompile exclude matchers and reuse walker file types (#617) ([49a1de2](https://github.com/rvben/rumdl/commit/49a1de2c49890b4ec76103ce1030ab5064c5c0ca))

## [0.1.89](https://github.com/rvben/rumdl/compare/v0.1.88...v0.1.89) - 2026-05-06

### Added

- **md031**: enforce blank lines around Azure DevOps colon code fences ([488a157](https://github.com/rvben/rumdl/commit/488a157100483f759e83ec1ba5de95304229bb9e))
- **lint_context**: wire Azure DevOps colon fence detection and extend code_blocks ([a9dc0cd](https://github.com/rvben/rumdl/commit/a9dc0cda40768c856fa6aa2ffda0ca051f0cf6f5))
- **lint_context**: add colon fence detection for Azure DevOps flavor ([b2a742b](https://github.com/rvben/rumdl/commit/b2a742b3c428603f15829e1896067c9a3bf4a19f))
- **flavor**: add AzureDevOps flavor variant with colon code fence support ([59592e5](https://github.com/rvben/rumdl/commit/59592e54f7f38e6f12d98df648bd352871958062))

### Fixed

- **md046**: replace index loop with iterator to satisfy clippy needless_range_loop ([605c3da](https://github.com/rvben/rumdl/commit/605c3da577d2db53f29b09786bcfc271ba544b7e))
- **md048**: skip colon fence lines in style detection for Azure DevOps flavor ([b4833fa](https://github.com/rvben/rumdl/commit/b4833fac7403dab16c710f22312f1f2c76be5edc))
- **md046**: skip colon fence lines in style detection for Azure DevOps flavor ([386330c](https://github.com/rvben/rumdl/commit/386330cb0d1b315fe82eb15c7102ef54e03ff9b1))
- **md055**: normalize style config to snake_case so kebab-case values are applied ([8d4dfd2](https://github.com/rvben/rumdl/commit/8d4dfd2c6d93ffd6622464130e178f4d00ace75b))

## [0.1.88](https://github.com/rvben/rumdl/compare/v0.1.87...v0.1.88) - 2026-05-04

### Added

- **md051,md052**: handle Pandoc implicit header refs and divergent slugs ([8805001](https://github.com/rvben/rumdl/commit/8805001ba74297b912fbe8cc8929f78e2a44f01b))
- **md042**: document parser-level exclusion of Pandoc inline footnotes, example refs, and implicit header refs ([6e4f7d8](https://github.com/rvben/rumdl/commit/6e4f7d891662c4981132ab8944e70a05ad7396ac))
- **md040**: accept Pandoc {=format} raw blocks; keep {r}/{python} Quarto-only ([f4e446f](https://github.com/rvben/rumdl/commit/f4e446febe76f036000911954f92a901edb04947))
- **md038**: skip Pandoc inline code attribute syntax ([db18bba](https://github.com/rvben/rumdl/commit/db18bbaad28a5f5ffa98027679f03a8c2f9acdc9))
- **md037**: skip Pandoc sub/superscripts and bracketed spans ([80a2be6](https://github.com/rvben/rumdl/commit/80a2be686d6d92a4fbdf8117541ed52164877ae5))
- **md034**: skip URLs inside Pandoc line blocks and metadata ([24469fc](https://github.com/rvben/rumdl/commit/24469fc9ab8011f4b7097954779137031e2057e7))
- **md029**: skip Pandoc example-list markers under Pandoc-compatible flavor ([2421618](https://github.com/rvben/rumdl/commit/24216185a3e8c6592cc6cde1159efdb2ffdc564a))
- **pandoc**: add is_pandoc_raw_block_lang helper ([60fb48f](https://github.com/rvben/rumdl/commit/60fb48f1b7d669c1f8311b2f7c2ec6bc2b972f7e))
- **pandoc**: detect multi-line tables ([52c242a](https://github.com/rvben/rumdl/commit/52c242adcd175cadc2031ee5c1984026cc14890c))
- **pandoc**: detect grid tables ([f331d65](https://github.com/rvben/rumdl/commit/f331d65f96cb5c2cb25c5ec1ff34da109395ae0b))
- **pandoc**: detect multi-block YAML metadata ([0869d66](https://github.com/rvben/rumdl/commit/0869d66fae94b0a1b3a82c975db8d780afee0244))
- **pandoc**: detect pipe-table captions ([44a20aa](https://github.com/rvben/rumdl/commit/44a20aa2128fc6d65a06905e362b156d96f4d36d))
- **pandoc**: detect line blocks ([8f9590a](https://github.com/rvben/rumdl/commit/8f9590a9c589a0ee671e4b3d85b7223eef6967ca))
- **pandoc**: detect bracketed spans ([0023c4a](https://github.com/rvben/rumdl/commit/0023c4adbb4cd5a3a038f30c7db59a2d912a92c0))
- **pandoc**: detect inline code attribute syntax ([0cced5f](https://github.com/rvben/rumdl/commit/0cced5f9d5f736dffa817138bbd743e527f14d82))
- **pandoc**: detect subscripts and superscripts ([d015748](https://github.com/rvben/rumdl/commit/d01574873fd567d7c773e1b43a1aeb943dc170bb))
- **pandoc**: detect example lists and references ([ae9aeba](https://github.com/rvben/rumdl/commit/ae9aeba8144afb7eb98c85d519c384f2d2352925))
- **pandoc**: detect implicit header references ([f290047](https://github.com/rvben/rumdl/commit/f2900471d6f3fe4dcf9af3c35f3c2f6bb77b668b))
- **pandoc**: detect inline footnotes ^[note] ([b021786](https://github.com/rvben/rumdl/commit/b0217865145d1b9e7d271de25a2b29d6a9c9c103))
- **rules**: re-gate Pandoc-syntax skips on is_pandoc_compatible() ([b9748c2](https://github.com/rvben/rumdl/commit/b9748c281d000c12ef55fa40386bb7b8a3ed075f))
- **lint_context**: gate Pandoc pre-pass on is_pandoc_compatible() ([c342c93](https://github.com/rvben/rumdl/commit/c342c939e34a61b4b2bb5cf705ffc7d52e3eeeb1))
- **cli**: accept --flavor pandoc ([5c83805](https://github.com/rvben/rumdl/commit/5c83805590b0f5270e66d47994563077bf7c7dee))
- **flavor**: add is_pandoc_compatible() helper ([7c5964c](https://github.com/rvben/rumdl/commit/7c5964c3c46d26d80f7528a4c8c52a3b245e54a4))
- **flavor**: add Pandoc variant to MarkdownFlavor ([af7b6d3](https://github.com/rvben/rumdl/commit/af7b6d31fa8759b0537c5f148f5a95d87e87c1d2))

### Fixed

- **server**: resolve clap --config arg collision causing panic ([deb93ef](https://github.com/rvben/rumdl/commit/deb93ef5b60fccf7c113606191ad795452c73506))
- **md051**: emit Pandoc auto_identifiers suffix slugs for duplicate headings ([33c858e](https://github.com/rvben/rumdl/commit/33c858e0e11c583ce494163963da379a14b1f99a))
- **md040**: accept Pandoc {.class} code attributes as language declaration ([10a5a8e](https://github.com/rvben/rumdl/commit/10a5a8ee278972fb3962a8f1be43f2c334d42c80))
- **pandoc**: exclude link labels from citation detection ([186533b](https://github.com/rvben/rumdl/commit/186533b13ef83729aa5ae19dd50c060c0dc2a846))
- **pandoc**: require citation `@` to sit at a citation boundary ([f4df478](https://github.com/rvben/rumdl/commit/f4df478bfc75762dd16c1a1e6e900e6341b4f268))
- **md038**: keep checking inner whitespace on attributed code spans ([1bc9bef](https://github.com/rvben/rumdl/commit/1bc9befa1dc18c2b4225c1205ac811e03377f606))
- **md063**: keep numeric ordinals lower-cased in title case ([ef3d881](https://github.com/rvben/rumdl/commit/ef3d881ce47b17ee7e1ef54566f958aea7f77189))
- **MD009**: allow br_spaces on paragraph lines in strict mode ([526ec41](https://github.com/rvben/rumdl/commit/526ec4189984e8c1c7a6af7d30afba0c2bd24917))
- **MD013**: preserve wildcard asterisks during reflow (#604) ([012c477](https://github.com/rvben/rumdl/commit/012c4779e4c55f7653480c5741199c6584c2bc5e))

## [0.1.87](https://github.com/rvben/rumdl/compare/v0.1.86...v0.1.87) - 2026-05-02

### Added

- **config**: fall back to ~/.rumdl.toml and ~/rumdl.toml as user config ([8557089](https://github.com/rvben/rumdl/commit/855708960aa85877d1fb4aff0c116cb01348020c))

### Fixed

- **code-block-tools**: use yamlfmt lint mode for YAML (#606) ([0296f86](https://github.com/rvben/rumdl/commit/0296f8691e253baa77b53a3c52f7c95f4b7acbf2))
- **MD038**: preserve spaces around nested backticks (#605) ([a9552c6](https://github.com/rvben/rumdl/commit/a9552c652e070e34042e47e07096ef16730a19d6))
- **MD013**: keep closing quote with parenthetical splits (#601) ([9a47b99](https://github.com/rvben/rumdl/commit/9a47b99ba60771902c3d0d3346456e0ae38a3d6e))

## [0.1.86](https://github.com/rvben/rumdl/compare/v0.1.85...v0.1.86) - 2026-05-01

### Added

- **cli**: support inline TOML overrides via --config ([ae5461f](https://github.com/rvben/rumdl/commit/ae5461f2b0d4eaf4724b3d800b82f90b45c949fc))

## [0.1.85](https://github.com/rvben/rumdl/compare/v0.1.84...v0.1.85) - 2026-04-30

### Added

- **md051**: add ignore-case and ignored-pattern for markdownlint parity ([4535a2b](https://github.com/rvben/rumdl/commit/4535a2b48486940551e3fe1b2dede137ebde8a48))
- **md013**: add heading-line-length, code-block-line-length, stern ([6c22f82](https://github.com/rvben/rumdl/commit/6c22f82fd08c21721f0fbb0d8c23cfe32c3e2df0))
- **md033**: add table-allowed-elements option for markdownlint parity ([10bdc18](https://github.com/rvben/rumdl/commit/10bdc18e09eb92dac69aa550326efdfdbbb59521))
- **md027**: add list-items option for opt-in markdownlint parity ([2589aad](https://github.com/rvben/rumdl/commit/2589aadd813bfb2afe925b0e59cb81ea6512b42b))
- **md060**: add aligned-delimiter option for markdownlint parity ([ce6eaac](https://github.com/rvben/rumdl/commit/ce6eaaca77ea3a4ebd0cd2249e518378afe47874))

### Fixed

- **md051**: unify ignore-case and ignored-pattern across same-doc and cross-file paths ([3c295bc](https://github.com/rvben/rumdl/commit/3c295bc4e3780c6bf4a6556f2a5986732d77a6a8))
- **config**: initialize canonical_project_root_cache in From impl ([306777d](https://github.com/rvben/rumdl/commit/306777d0c61b9e4090e39aceb37f5a64b35ed069))
- **md013**: require GFM table evidence before classifying list-item line ([a04f742](https://github.com/rvben/rumdl/commit/a04f7421229485c91393e5b4b798a9c923249217))
- **config**: log when normalize_match_path falls back to raw absolute path ([6a6ceed](https://github.com/rvben/rumdl/commit/6a6ceedd44ae338cc58803b805f2740fba35c967))
- **md013**: preserve tables nested inside list items during reflow ([fc3f89d](https://github.com/rvben/rumdl/commit/fc3f89de7fc7b45da5d6d685d43dcbdeefb3465c))
- **config**: fall back to cwd when normalizing per-file glob paths ([360bde1](https://github.com/rvben/rumdl/commit/360bde1940fd3961e5ca88d4c8a021aa171c9a1a))
- **md054**: include trailing `[]` in collapsed link span ([caa3acc](https://github.com/rvben/rumdl/commit/caa3acc5e8c9248a5e12a84e8282a90d31631421))

### Performance

- **config**: cache canonical project_root and harden silent-fallback diagnostic ([d4ea4ea](https://github.com/rvben/rumdl/commit/d4ea4ea081b215200fc8a9cade9f893d1616d8b8))

## [0.1.84](https://github.com/rvben/rumdl/compare/v0.1.83...v0.1.84) - 2026-04-28

### Added

- **md054**: atomic ref-emit fixes via Fix.additional_edits ([d1b757c](https://github.com/rvben/rumdl/commit/d1b757c5c48c2e891eeea67d1d98de9dde833054))

### Fixed

- **md054,lsp**: exact EOL counting and UTF-16 LSP positions ([b8488b5](https://github.com/rvben/rumdl/commit/b8488b5b109d51696dabd2f460e31f5e272e9a4a))
- **fix_utils**: preserve source order for same-offset zero-width inserts ([06b786c](https://github.com/rvben/rumdl/commit/06b786cdd39a90342db3b41763fff8b32735615d))
- **md064**: skip column-aligned list blocks ([0175b7c](https://github.com/rvben/rumdl/commit/0175b7cb690f2d1f642a80337ec6c65786721c86))
- **md046**: recognize list-internal indented code blocks ([476c8d8](https://github.com/rvben/rumdl/commit/476c8d8b5b1b9fae29fd761d50629a5465c40f8d))
- **md036**: default fix=true to match advertised FullyFixable capability ([3faac50](https://github.com/rvben/rumdl/commit/3faac5053f8ca66f66bbaf9ebd6259c02efae5b5))
- **md076**: prefer tight on Consistent style ties ([8ed1e30](https://github.com/rvben/rumdl/commit/8ed1e30193596748b0550278c0309eaa66aacb09))
- **lsp**: canonicalize rule-name lists at Config boundaries ([51932d9](https://github.com/rvben/rumdl/commit/51932d9dd68412868a110178a668789c73fb0938))

## [0.1.83](https://github.com/rvben/rumdl/compare/v0.1.82...v0.1.83) - 2026-04-26

### Fixed

- **lsp**: respect --config flag in server mode ([40f2a9d](https://github.com/rvben/rumdl/commit/40f2a9d1cd046a44282fb100e8f42052fa1e0ac0))

## [0.1.82](https://github.com/rvben/rumdl/compare/v0.1.81...v0.1.82) - 2026-04-25

### Added

- **md057**: fall back to project root when resolving absolute links ([3df4ed0](https://github.com/rvben/rumdl/commit/3df4ed00d77fe0d3d94f56ba17a1a60cef170c47))

## [0.1.81](https://github.com/rvben/rumdl/compare/v0.1.80...v0.1.81) - 2026-04-24

### Added

- **md057**: add relative_to_roots option for absolute link validation ([e911919](https://github.com/rvben/rumdl/commit/e91191941703dd2095b6b3d4b1d6633f4031d35c))
- **md024**: treat headings with different {#custom-id} anchors as distinct ([0b4dadb](https://github.com/rvben/rumdl/commit/0b4dadb54a1d519a3316360bd87d3690c30e09fd))

### Fixed

- **md013**: don't warn on under-limit list items in normalize mode ([3e08094](https://github.com/rvben/rumdl/commit/3e0809434f523db0c72d16712e7800bd257c475c))
- **fmt**: honor <div markdown> opt-in across all flavors ([4c9c8dc](https://github.com/rvben/rumdl/commit/4c9c8dcffafd982451970ab87a6daf8196575612))
- **docs**: restore grid-cards formatting on landing page ([5acba85](https://github.com/rvben/rumdl/commit/5acba85bc6c3e4e6dd43d78ee4b654ffafd38ce7))
- **md005,md032**: preserve nesting under tight continuation followed by sub-list ([993c0f5](https://github.com/rvben/rumdl/commit/993c0f55d85453d5c70256416c24e7a13b5dbf64))

## [0.1.80](https://github.com/rvben/rumdl/compare/v0.1.79...v0.1.80) - 2026-04-22

### Added

- **wasm**: validate rule-config value types at parse time ([ab3d3d5](https://github.com/rvben/rumdl/commit/ab3d3d547eb58ac093f52a5678b65d59e6602541))
- **wasm**: honor exclude patterns via path-aware check() and fix() ([e578308](https://github.com/rvben/rumdl/commit/e578308978f04e582acedf014ff75b4890ceca44))

## [0.1.79](https://github.com/rvben/rumdl/compare/v0.1.78...v0.1.79) - 2026-04-22

### Fixed

- **md051**: strip HTML comments from heading anchors ([e4e3c4b](https://github.com/rvben/rumdl/commit/e4e3c4b79126b7d8a90357edcba044ed7d473404))
- **md077**: accept task-item post-checkbox column to break MD013 reflow cycle ([1c3cbef](https://github.com/rvben/rumdl/commit/1c3cbef4cb2a5e0c9ff9c810c5012018f9ee3e18))
- **lint-context**: honor CommonMark Type-1 HTML blocks ([6f37e49](https://github.com/rvben/rumdl/commit/6f37e49cf9f54bf56c20bb88309cf7e9a052946a))

## [0.1.78](https://github.com/rvben/rumdl/compare/v0.1.77...v0.1.78) - 2026-04-21

### Fixed

- **lsp**: discover .config/rumdl.toml when walking up from a file ([9d32fa7](https://github.com/rvben/rumdl/commit/9d32fa76b8d6baac3387ce588758a3bec6a3390a))

## [0.1.77](https://github.com/rvben/rumdl/compare/v0.1.76...v0.1.77) - 2026-04-21

### Fixed

- **md046**: ignore container content when detecting code-block style ([2685388](https://github.com/rvben/rumdl/commit/2685388a223764504d6a994118605d1a2890aadd))

## [0.1.76](https://github.com/rvben/rumdl/compare/v0.1.75...v0.1.76) - 2026-04-19

### Fixed

- **cli**: error when --config path does not exist ([c328c11](https://github.com/rvben/rumdl/commit/c328c110b8ae538d040875d142d4bd130e2cb83e))

## [0.1.75](https://github.com/rvben/rumdl/compare/v0.1.74...v0.1.75) - 2026-04-19

### Added

- **cli**: add -c short alias for --config ([3aaaca4](https://github.com/rvben/rumdl/commit/3aaaca431bb649567b99c887b4d29d241b34b891))

## [0.1.74](https://github.com/rvben/rumdl/compare/v0.1.73...v0.1.74) - 2026-04-18

### Fixed

- **md077**: emit atomic compound fix for under-indented fences in lists ([455822c](https://github.com/rvben/rumdl/commit/455822c55ca947ea9065edf09e4303a596a471f7))
- **doctests**: correct rotted imports and blockquote indent assertions ([0238728](https://github.com/rvben/rumdl/commit/0238728025b2a4676b01d060b8380538972c4376))

## [0.1.73](https://github.com/rvben/rumdl/compare/v0.1.72...v0.1.73) - 2026-04-17

### Fixed

- **test**: make test_performance_md051 actually exercise MD051 ([c550ef6](https://github.com/rvben/rumdl/commit/c550ef68738a623e040e512db722fe7235a36242))
- **md013,bench**: enforce CommonMark 3-space indent on thematic breaks; hoist LintContext out of bench loop ([1aafb9a](https://github.com/rvben/rumdl/commit/1aafb9a7997a0e04a4d98963ec446847ee7cd3f8))

## [0.1.72](https://github.com/rvben/rumdl/compare/v0.1.71...v0.1.72) - 2026-04-14

### Added

- **config**: resolve rule aliases in config get command ([69058cd](https://github.com/rvben/rumdl/commit/69058cd8085cad805fd421785b8a4a805b07c956))
- **import**: support JSONC comments in markdownlint config files ([26ae457](https://github.com/rvben/rumdl/commit/26ae4570b5a1e9b622994506216b08e40c5a2011))
- **cli**: introduce FmtArgs with formatter-appropriate interface ([dce2b40](https://github.com/rvben/rumdl/commit/dce2b40f90767a8c48ee65322108bb237f6b2f60))

### Fixed

- **md034**: detect code spans inside MDX JSX component bodies ([d881713](https://github.com/rvben/rumdl/commit/d881713f87f8439c2c478d094f9946ef4bc386c0))
- **md025**: cascade level adjustment to subordinate headings when demoting duplicate title ([2399dca](https://github.com/rvben/rumdl/commit/2399dcada39b6dd367a25d3d81437248553555f2))
- **formatter**: inline format args to satisfy clippy ([250a194](https://github.com/rvben/rumdl/commit/250a1940d6d26d6ff9b3c54158e9f492d3fb9748))
- **commands**: resolve rule aliases in explain and rule commands ([5d04351](https://github.com/rvben/rumdl/commit/5d0435139d275e1485b832c3608e230f1278e63c))
- use verified fix counts in summaries and correct dry-run label ([cd55dc1](https://github.com/rvben/rumdl/commit/cd55dc10f5a946cf42fdc79167dc7d50a8022ca9))

## [0.1.71](https://github.com/rvben/rumdl/compare/v0.1.70...v0.1.71) - 2026-04-13

### Added

- **config**: support bare rule name in rumdl config get ([8369fb1](https://github.com/rvben/rumdl/commit/8369fb1b4bec52649ea880556075e48845e0b833))

### Fixed

- **config**: move test module to end of flavor.rs to satisfy clippy items_after_test_module ([e30714d](https://github.com/rvben/rumdl/commit/e30714d0c2b9840dc13e1bde3dcc31a05f2226e1))
- **config**: load user config alongside discovered markdownlint project config ([c0f79c1](https://github.com/rvben/rumdl/commit/c0f79c195ff6a7490072dc7209f9703ec99cb97e))
- **config**: display global.flavor as lowercase quoted string in rumdl config output ([b162295](https://github.com/rvben/rumdl/commit/b16229569551ced22026508bc45b28c08a83a166))

## [0.1.70](https://github.com/rvben/rumdl/compare/v0.1.69...v0.1.70) - 2026-04-12

### Fixed

- **MD044**: do not flag proper names inside bare-domain link text ([56a45df](https://github.com/rvben/rumdl/commit/56a45dfa92eb271a56cc8a9d4dc187fa732f1650))

## [0.1.69](https://github.com/rvben/rumdl/compare/v0.1.68...v0.1.69) - 2026-04-10

### Fixed

- **MD055,MD056**: emit per-row fixes to preserve inline-disabled rows ([099443f](https://github.com/rvben/rumdl/commit/099443ff13a00de1d6cd53fdeaa6d724daff1eb2))
- **MD073**: make should_skip case-insensitive to match detect_toc_region ([3d5ad7b](https://github.com/rvben/rumdl/commit/3d5ad7b6c544a943d4a57ee5b1c0248cd1864b18))
- **MD050**: use skip-context-aware detection for consistent mode target style ([a82362d](https://github.com/rvben/rumdl/commit/a82362dc29eaaaf9db7d834205fb137d9bc807e4))
- **MD044**: use byte-based Fix range to handle multi-byte content on line ([e85e032](https://github.com/rvben/rumdl/commit/e85e0327bc407db3f86cbece302e384282f0e45e))
- apply_warning_fixes returns content unchanged when no fixes present ([a892a90](https://github.com/rvben/rumdl/commit/a892a907b77010c3d3650a30983278c99939dd79))
- **md013**: reflow overlong single-line normalize content ([cfa6954](https://github.com/rvben/rumdl/commit/cfa69540fd570c1e6f59d59f6ec52c2b89e5422a))
- **MD055**: preserve trailing newline in check() Fix replacement for end-of-document tables ([7cebfcb](https://github.com/rvben/rumdl/commit/7cebfcb9690763c31920c12e753553f65bd1350e))

## [0.1.68](https://github.com/rvben/rumdl/compare/v0.1.67...v0.1.68) - 2026-04-08

### Fixed

- **MD039**: preserve link titles and image captions when trimming spaces ([845bcb3](https://github.com/rvben/rumdl/commit/845bcb3b5b010499d74a094d5e5042a5caa09243))
- **MD025**: preserve closing hashes when demoting closed ATX headings ([58b690d](https://github.com/rvben/rumdl/commit/58b690d18c7fcd1f95bf509d31106c59ec791260))
- **MD040**: preserve existing info string attributes when adding language ([c46da6a](https://github.com/rvben/rumdl/commit/c46da6ab6325d4e760a4f6129050543a4b78485f))
- **MD026**: include setext H1 underlines in likely_has_headings check ([83dbca2](https://github.com/rvben/rumdl/commit/83dbca2b0860cf712aaaabc63bc941010305ef22))
- skip overlapping fix ranges in apply_warning_fixes to prevent data corruption ([2ecf48c](https://github.com/rvben/rumdl/commit/2ecf48c60ea187e32ece6ef93f1ec9f648ad1ff1))
- **MD025**: prevent infinite demotion loop when configured level is 6 ([b4a6d3d](https://github.com/rvben/rumdl/commit/b4a6d3d7c7ce6349c389a23d89d85d9dbb98fd43))
- **MD046**: correctly match closing fence by opener length in fix() ([1e03cae](https://github.com/rvben/rumdl/commit/1e03cae513b7e34530109c11f82b469f77477fd3))
- **MD030**: align fix() with check() for parser-recognized list items ([96aa7aa](https://github.com/rvben/rumdl/commit/96aa7aa3c3307ad534c1c65c2dd0dafb6e583532))
- **MD030**: check nested list items regardless of indentation depth ([423435f](https://github.com/rvben/rumdl/commit/423435f1d8aa304bd6f3022e9c930adc88b74af4))
- **MD044**: skip URL after WikiLink double-bracket links ([f2390c8](https://github.com/rvben/rumdl/commit/f2390c89f9d3e0677f5f14cde8519cc825d6d52d))
- **MD013**: correct line-length boundary check when indentation is stripped ([7620cd6](https://github.com/rvben/rumdl/commit/7620cd6170d81078738bdaa6e39819ce9630cd31))
- **MD013**: preserve indentation of list continuation lines after nested lists ([a4cb7c0](https://github.com/rvben/rumdl/commit/a4cb7c006f00765aef890d7aec8e15d6ebd99459))
- **MD013**: recognize "St." as abbreviation in sentence-per-line mode ([31c76cf](https://github.com/rvben/rumdl/commit/31c76cf778acb9effab04597cfa0dd68aa4ba259))

## [0.1.67](https://github.com/rvben/rumdl/compare/v0.1.66...v0.1.67) - 2026-04-04

### Added

- **MD077**: detect over-indented tight continuation lines ([a1e100d](https://github.com/rvben/rumdl/commit/a1e100d71509d2ac509f749bc9fcc492c0b146a3))
- **docs**: add interactive playground page powered by rumdl-wasm ([3352b87](https://github.com/rvben/rumdl/commit/3352b87785c8d35e7ee5361dda1c994f37059154))

### Fixed

- **MD077**: correct nested list tight continuation false positive ([12f34e3](https://github.com/rvben/rumdl/commit/12f34e304f58cdd8292ca0ddbf4371ff61e1bc3f))
- **MD077**: skip deeply indented list markers in tight continuation check ([3455ae9](https://github.com/rvben/rumdl/commit/3455ae9b863746ef2f46aa8200c0f06601124095))
- **ci**: use nextest archive in pre-push hook to prevent binary race ([fccfe9a](https://github.com/rvben/rumdl/commit/fccfe9a1a36943b4d2f5168817a9973da0bd47c0))
- remove orphaned doc comments causing clippy warnings ([0dd98b4](https://github.com/rvben/rumdl/commit/0dd98b4cb850edd9300471d0d632bd0e370640ac))
- **docs**: prevent playground panels from shrinking after Fix All ([e209ce6](https://github.com/rvben/rumdl/commit/e209ce677724ed5bbd6761bb18a2e81b9138383f))
- **MD064**: skip spaces after list markers inside blockquotes ([36fbeae](https://github.com/rvben/rumdl/commit/36fbeae45db14a05f8bf4590a9b4a637a6d83392))
- **docs**: replace npmjs.com link with github link in playground ([da60e47](https://github.com/rvben/rumdl/commit/da60e47abc317d021ae4ca58d3148da2848839d3))
- **docs**: load rumdl-wasm from jsdelivr without version pin ([e781e6b](https://github.com/rvben/rumdl/commit/e781e6be71119d47c2f55091d8552b833847904b))

## [0.1.66](https://github.com/rvben/rumdl/compare/v0.1.65...v0.1.66) - 2026-04-02

### Added

- **vscode**: implement multiline warning range support in VS Code fix simulation ([7e4e70b](https://github.com/rvben/rumdl/commit/7e4e70b64496609fb4b4038cd95fb0b3f911eda2))

### Fixed

- **md075**: skip pipes inside math spans to prevent false positives ([0420515](https://github.com/rvben/rumdl/commit/0420515230f5f94aaa458e41c960cbd71074d313))

## [0.1.65](https://github.com/rvben/rumdl/compare/v0.1.64...v0.1.65) - 2026-04-02

### Added

- **config**: add extends field for config inheritance ([abc0971](https://github.com/rvben/rumdl/commit/abc0971f89fae50b3272fa955ea515778cbffeb9))
- **lsp**: add enableLinkNavigation config option ([7384ff0](https://github.com/rvben/rumdl/commit/7384ff0c23dac2b5c45763c2a8664235c476660e))

### Fixed

- **lint_context**: detect math blocks inside blockquotes ([b72158f](https://github.com/rvben/rumdl/commit/b72158f514b99fef5bb09f8ee26ae2cf18f89737))
- **lint_context**: suppress list detection inside math blocks ([30f4ae0](https://github.com/rvben/rumdl/commit/30f4ae034be4f401db52cfe77dfe7d46e729f4e7))
- **md063**: capitalize words following period-terminated tokens in title case ([4d03cc9](https://github.com/rvben/rumdl/commit/4d03cc99633b54a279d48102f17e5a2387d3fd7c))

## [0.1.64](https://github.com/rvben/rumdl/compare/v0.1.63...v0.1.64) - 2026-03-31

### Added

- **lsp**: add enableLinkNavigation config option ([3056d7c](https://github.com/rvben/rumdl/commit/3056d7cb434c7921272440f3487e2e9041413602))

### Fixed

- **md063**: capitalize words following period-terminated tokens in title case ([0adc21f](https://github.com/rvben/rumdl/commit/0adc21fd661f1e5f6f26d66b531bd32b32d60ff5))

## [0.1.63](https://github.com/rvben/rumdl/compare/v0.1.62...v0.1.63) - 2026-03-31

### Added

- **md013**: treat parentheticals as semantic units in semantic-line-breaks reflow ([c250d34](https://github.com/rvben/rumdl/commit/c250d34d51ef076c115b154acb86b45d1e0d4f9f))

### Fixed

- **md013**: protect parenthetical groups from break-word splits and premature merging ([48e32aa](https://github.com/rvben/rumdl/commit/48e32aa803611b7f7d0edbdb4394a58a031b8447))
- **md013**: attach trailing clause punctuation to closing paren in slb reflow ([4dc60fd](https://github.com/rvben/rumdl/commit/4dc60fda458e5238345b5aeb59e983b6f3bbe520))
- make empty CHANGELOG entry a hard error in release verification ([875bff7](https://github.com/rvben/rumdl/commit/875bff7a8e1a7e41bdec30a9cf22fc78470d4dc3))

## [0.1.62](https://github.com/rvben/rumdl/compare/v0.1.61...v0.1.62) - 2026-03-27

### Added

- **config**: Support markdownlint-cli2 configuration format — the `config:` wrapper key is automatically detected and unwrapped ([#547](https://github.com/rvben/rumdl/issues/547))
- **config**: Auto-discover `.markdownlint-cli2.jsonc`, `.markdownlint-cli2.yaml`, and `.markdownlint-cli2.yml` config files with correct precedence over plain `.markdownlint.*` files

### Fixed

- **MD057**: Reset file existence cache in `cross_file_check()` to prevent stale LSP diagnostics after fixing broken links ([#548](https://github.com/rvben/rumdl/issues/548))

## [0.1.61](https://github.com/rvben/rumdl/compare/v0.1.60...v0.1.61) - 2026-03-26

### Added

- **MD018**: Add `tags` config option to recognize `#word` patterns as tags independently of flavor ([#544](https://github.com/rvben/rumdl/issues/544))

### Fixed

- **MD042**: Treat bare `#` URL as empty link ([#546](https://github.com/rvben/rumdl/issues/546))
- **MD013**: Ignore punctuation inside inline code for sentence splitting ([#545](https://github.com/rvben/rumdl/issues/545))
- **MD063**: Skip invalid headings like Obsidian-style tags ([#544](https://github.com/rvben/rumdl/issues/544))

## [0.1.60](https://github.com/rvben/rumdl/compare/v0.1.59...v0.1.60) - 2026-03-25

### Fixed

- **MD007**: Fix `start_indented` not respecting text-aligned indentation for unordered lists nested under ordered lists ([#541](https://github.com/rvben/rumdl/issues/541))

### Changed

- Normalize documentation URLs to lowercase for consistent paths
- Fix broken links: VS Code marketplace publisher ID, Ruff docs URL, deprecated rule references
- Add Cloudflare Pages redirects for backward compatibility
- Add lychee link checker to CI for pre-deploy link validation (thanks @sglre6355 in [#542](https://github.com/rvben/rumdl/pull/542))

## [0.1.59](https://github.com/rvben/rumdl/compare/v0.1.58...v0.1.59) - 2026-03-24

### Fixed

- **MD053**: Resolve false positive for reference links used inside multi-line footnote bodies ([#540](https://github.com/rvben/rumdl/issues/540))
  - Root cause: `ENABLE_OLD_FOOTNOTES` parser option caused footnote continuation lines to be misidentified as indented code blocks, hiding reference usages from MD053
  - Switched to `ENABLE_FOOTNOTES` and unified all pulldown-cmark parser option sets across the codebase
  - Added `in_footnote_definition` field to `LineInfo` for proper footnote body detection
- **MD005, MD007, MD030, MD032, MD046**: Skip footnote definition body content to prevent false positives on list indentation, spacing, and code block style within footnotes
- **MD045**: Recognize Obsidian wikilink image alt text (`![[image|alt text]]`) as valid
- **Output**: Suppress summary text in machine-readable output formats (JSON, SARIF, etc.)

## [0.1.58](https://github.com/rvben/rumdl/compare/v0.1.57...v0.1.58) - 2026-03-22

### Fixed

- **MD037**: Detect spacing issues in bold metadata patterns like `** Key**: value` — the doc pattern exemption was too broad, suppressing valid MD037 warnings when `**` was followed by `:` (thanks @vEnhance in [#539](https://github.com/rvben/rumdl/pull/539))
- **MDX support**: All rules now skip MDX comments (`{/* ... */}`) alongside HTML comments — MD010, MD011, MD018, MD022, MD028, MD030, MD032, MD033, MD034, MD036, MD046, MD052, MD066, MD067, MD068, MD069, MD070, MD075, MD076, MD077

## [0.1.57](https://github.com/rvben/rumdl/compare/v0.1.56...v0.1.57) - 2026-03-20

### Fixed

- **MD041**: MDX-style inline disable comments (`{/* <!-- rumdl-disable MD041 --> */}`) now correctly suppress MD041 ([#538](https://github.com/rvben/rumdl/issues/538))
- **MD041**: Extracted shared `first_content_line_idx()` helper to prevent check/fix path inconsistencies

## [0.1.56](https://github.com/rvben/rumdl/compare/v0.1.55...v0.1.56) - 2026-03-19

### Added

- **MD057**: Obsidian attachment folder auto-detection when `flavor = "obsidian"` is set — supports all 4 Obsidian attachment modes (vault root, named folder, same as file, subfolder under file) ([#537](https://github.com/rvben/rumdl/issues/537))
- **MD057**: New `search-paths` config option for specifying additional directories to search when resolving relative links

## [0.1.55](https://github.com/rvben/rumdl/compare/v0.1.54...v0.1.55) - 2026-03-19

### Fixed

- **MD064**: Fixed false positives inside indented fenced code blocks when `---` horizontal rules appear later in the document ([#536](https://github.com/rvben/rumdl/issues/536))
  - Replaced `Options::all()` with an explicit pulldown-cmark option allowlist, excluding `ENABLE_YAML_STYLE_METADATA_BLOCKS` which misinterprets `---` horizontal rules as YAML metadata delimiters (works around [pulldown-cmark#1000](https://github.com/pulldown-cmark/pulldown-cmark/issues/1000))
  - rumdl handles front matter detection independently and correctly (requires `---` at line 1, not anywhere in the document)

## [0.1.54](https://github.com/rvben/rumdl/compare/v0.1.53...v0.1.54) - 2026-03-18

### Fixed

- **MD013**: Lines consisting entirely of inline HTML (e.g., badge links `<a href="..."><img .../></a>`) are no longer flagged when `strict = false` ([#535](https://github.com/rvben/rumdl/issues/535))
  - Two-tier detection: lines where all content is inside HTML tags, and lines that start/end with tags containing URL attributes (`href`, `src`, `srcset`, `poster`)
  - HTML-only lines are also treated as paragraph boundaries in reflow mode, preventing them from being merged into adjacent prose

## [0.1.53](https://github.com/rvben/rumdl/compare/v0.1.52...v0.1.53) - 2026-03-16

### Fixed

- **MD013**: Fixed reflow dedenting paragraph after code block out of admonition inside list item ([#509](https://github.com/rvben/rumdl/issues/509))
  - Code block lines inside admonitions with 4-space list markers had both `in_admonition` and `in_code_block` flags set; the code block check ran first, prematurely flushing the admonition context
  - Admonition body reconstruction now correctly segments code blocks (preserved verbatim) from text paragraphs (reflowed)
  - CommonMark-correct fence matching: closing fences must match opening fence character type and minimum length, and cannot have info strings

## [0.1.52](https://github.com/rvben/rumdl/compare/v0.1.51...v0.1.52) - 2026-03-16

### Added

- **MD013**: New `blockquotes` config option to control line length checking inside blockquotes, and fix `paragraphs=false` to correctly skip paragraph content

### Fixed

- **MD044**: No longer flags proper names inside Markdown inline link URLs (`[text](url)`) or reference link labels (`[text][ref]`) within HTML comments, HTML blocks, and frontmatter where pulldown-cmark doesn't parse Markdown syntax ([#532](https://github.com/rvben/rumdl/issues/532))
- **MD044**: Handle double-escaped brackets (`\\[`) correctly in link URL detection
- **MD032**: Indented tables within list items are now treated as list continuation content instead of incorrectly triggering "list should be followed by blank line" ([#533](https://github.com/rvben/rumdl/issues/533))
- **MD032**: Use permissive indent threshold for ordered list table continuation, matching markdownlint-cli behavior and avoiding false positives on common patterns (e.g., 2-space indent under `1.`)

## [0.1.51](https://github.com/rvben/rumdl/compare/v0.1.50...v0.1.51) - 2026-03-14

### Fixed

- **Code block tools**: Ignore `BrokenPipe` when writing to tool stdin, fixing intermittent failures with tools that exit before consuming input (e.g., linters that validate without reading fully)

### Changed

- **MD076**: Continuation content detection now verifies indentation matches the parent list item's content column, preventing false exemptions with under-indented text

## [0.1.50](https://github.com/rvben/rumdl/compare/v0.1.49...v0.1.50) - 2026-03-14

### Added

- **MD076**: New `allow-loose-continuation` option permits blank lines around continuation paragraphs in tight lists, enabling tight inter-item spacing while visually separating multi-paragraph content within items ([#524](https://github.com/rvben/rumdl/issues/524))
- **MD013**: Reflow fix now supports footnote definitions (`[^id]: prose text`), including multi-paragraph footnotes with code blocks, blockquotes, tables, lists, and link reference definitions preserved verbatim ([#499](https://github.com/rvben/rumdl/issues/499))

### Fixed

- **MD013**: Link reference definitions inside footnotes no longer terminate footnote collection prematurely
- **MD013**: Fenced code block fence markers now require homogeneous characters (no mixed backtick/tilde)
- **Code block tools**: Error output now uses `file:line:col: [tool] message` format matching rumdl's own lint output, with `<standard input>:N:M:` references translated to absolute file positions and boilerplate stripped ([#521](https://github.com/rvben/rumdl/issues/521))

### Changed

- Upgrade all GitHub Actions from Node.js 20 to Node.js 24 (Node.js 20 deprecated June 2, 2026)

## [0.1.49](https://github.com/rvben/rumdl/compare/v0.1.48...v0.1.49) - 2026-03-14

### Fixed

- **Code block tools**: Error messages now include file path, line number, and language of the failing code block ([#521](https://github.com/rvben/rumdl/issues/521))
- **MD076**: Blockquotes in tight lists are now treated as structural content, preventing false positives ([#523](https://github.com/rvben/rumdl/issues/523))

## [0.1.48](https://github.com/rvben/rumdl/compare/v0.1.47...v0.1.48) - 2026-03-13

### Performance

- Replace O(n²) linear scans with binary search across hot paths in table detection, element parsing, math span checks, link/image lookups, and footnote scanning
- Eliminate redundant `Parser::new_ext()` calls in MD029, MD031, MD050, and MD054
- Merge link and image parsers into a single pulldown-cmark pass, reducing parsing overhead in `LintContext`
- Pre-compute link title ranges and lazy continuation detection in `LintContext` cache for binary search
- Replace FancyRegex with standard regex in MD020, MD034, MD044, MD053, MD066, MD067, and list_utils
- **MD035**: Replace 6 regex patterns with char-based thematic break detection
- **MD033**: Use binary search for HTML element lookups and windowed regex matching for tag parsing
- **MD034**: Skip regex passes on lines without relevant URL constructs
- **MD057**: Reuse `LintContext` code spans instead of redundant `ElementCache` parsing
- **Code block tools**: Skip redundant pulldown-cmark parse when no matching code blocks exist

### Fixed

- **MD007**: Blockquoted lists no longer corrupt the parent list indent stack
- **MD013**: Reflow now handles nested unordered list items and checkbox continuations correctly
- **MD013**: Blank lines between parent and nested list items are preserved during reflow
- **MD013**: Link reference definitions with titles are exempt from line length warnings
- **MD013**: MkDocs checkbox continuation indent uses base marker width
- **MD066/MD067**: Mid-line `[^id]:` is now treated as a reference, not a footnote definition
- **Code block tools**: Formatter no longer erases content when tool produces empty output
- **Code block tools**: Add missing format suffixes for tool detection

### Changed

- Corrected rule trait metadata (names and descriptions) across 35 rules
- Replaced `CodeRangesWithDetails` tuple with named `ParseResult` struct for clarity
- Deleted `ElementCache` struct, 31 dead regex patterns, and 8 dead utility functions from `regex_cache`
- Converted all remaining FancyRegex patterns to standard regex

## [0.1.47](https://github.com/rvben/rumdl/compare/v0.1.46...v0.1.47) - 2026-03-12

### Fixed

- **MD007**: MkDocs flavor now enforces 4-space indentation (`indent=4, style=fixed`) as required by Python-Markdown; conflicting user config emits a warning and is overridden ([#522](https://github.com/rvben/rumdl/issues/522))
- **MD013**: Reflow fix no longer dedents continuation paragraphs after code blocks inside admonitions in list items ([#509](https://github.com/rvben/rumdl/issues/509))
- **MD025**: Auto-fix now cascades heading demotion to child headings, preserving the document's heading hierarchy ([#525](https://github.com/rvben/rumdl/issues/525))
- **MD070**: Fence collision detection expanded to ~50 language identifiers (Python, JS, Shell, Rust, Go, YAML, etc.) where triple backtick sequences commonly appear ([#518](https://github.com/rvben/rumdl/issues/518))
- **MD070**: Auto-fix integration now works correctly in both CLI and LSP code action paths by including a complete `Fix` struct on warnings
- **MD046**: Removed redundant nested fence detection that produced false positives on Python code blocks containing embedded markdown
- **LSP**: Server now publishes empty diagnostics to invalidate client cache when switching to pull mode, preventing stale errors from persisting ([#517](https://github.com/rvben/rumdl/issues/517))

## [0.1.46](https://github.com/rvben/rumdl/compare/v0.1.45...v0.1.46) - 2026-03-11

### Added

- Per-rule `enabled = false` now actually disables rules; `enabled = true/false` is fully bidirectional and takes precedence over global `disable`/`extend-disable`/`extend-enable` lists ([#520](https://github.com/rvben/rumdl/issues/520))

### Fixed

- **MD032**: False positive for list continuation text in nested blockquotes ([#519](https://github.com/rvben/rumdl/issues/519))
- **MD014**: Now reports all violations per code block, not just the first ([#516](https://github.com/rvben/rumdl/issues/516))
- **MD033**: `allowed` and `disallowed` shorthand config options no longer produce unknown key warnings ([#508](https://github.com/rvben/rumdl/issues/508))
- **MD013**: `strict-sentences` alias now correctly recognized in config validation
- **MD049/MD050**: Skip mkdocstrings blocks in emphasis-related rules to prevent false positives ([#515](https://github.com/rvben/rumdl/issues/515))
- **Code block tools**: Strip ANSI codes, parse multi-line errors, and combine stdout/stderr for complete diagnostic output ([#506](https://github.com/rvben/rumdl/issues/506))
- **Code block tools**: Default `tombi` tool now runs `tombi lint` instead of `tombi format` when configured in the `lint` slot ([#506](https://github.com/rvben/rumdl/issues/506))
- **Config**: `enabled` key no longer rejected as unknown in per-rule config blocks ([#520](https://github.com/rvben/rumdl/issues/520))
- **Inline config**: Unified directive parser eliminates disambiguation bugs between enable/disable/configure directives

### Changed

- Consolidated ~110 test binaries into a single lib binary for faster builds
- Removed dead code from rule.rs, MD014, and code_block_utils modules

## [0.1.45](https://github.com/rvben/rumdl/compare/v0.1.44...v0.1.45) - 2026-03-10

### Added

- **MD013**: New `require-sentence-capital` option for sentence-per-line and semantic-line-breaks reflow modes. When set to `false`, periods are recognized as sentence boundaries without requiring an uppercase letter afterward ([#514](https://github.com/rvben/rumdl/issues/514))
- **MD013**: `!` and `?` are now always recognized as sentence boundaries regardless of the `require-sentence-capital` setting
- **MD013**: Single-letter initial detection (e.g., "J. K. Rowling") to prevent false sentence splits
- **MD013**: Expanded default abbreviation list with: vs, fig, no, vol, ch, sec, al

### Fixed

- **MD044**: Names inside backtick code spans in YAML frontmatter are no longer flagged when `code_blocks = false` ([#513](https://github.com/rvben/rumdl/issues/513))
- **MD051**: HTML/JSX tags in headings (e.g., `<Component />`, `<span>text</span>`) are now stripped before anchor generation, preventing false-positive broken link warnings ([#510](https://github.com/rvben/rumdl/issues/510))
- **MD032**: Complex nested lists with continuation paragraphs at parent indent levels are no longer incorrectly split into separate lists ([#512](https://github.com/rvben/rumdl/issues/512))
- **npm**: Binary downloaded from npm registry is now automatically made executable on macOS/Linux, fixing "permission denied" errors ([#511](https://github.com/rvben/rumdl/issues/511))

### Changed

- CI npm tests no longer pre-fix binary permissions, ensuring the auto-chmod logic is properly tested
- Release workflow test job now includes a lint step

## [0.1.44](https://github.com/rvben/rumdl/compare/v0.1.43...v0.1.44) - 2026-03-09

### Fixed

- **MD007**: Accept both text-aligned and fixed indent under ordered parents,
  resolving false positives with 4-space indentation config
  ([#504](https://github.com/rvben/rumdl/issues/504))
- **MD007**: Use accepted indent for stored content column, fixing inconsistent
  indent detection in nested lists
- **MD013/MD032/MD046**: Suppress false positives inside JSX component blocks
  (thanks @anaxite)
- **MD032**: Recognize parent-level continuation after nested list items,
  preventing false positive when a list continuation follows a nested item
  ([#507](https://github.com/rvben/rumdl/issues/507))
- **LSP**: Skip documentation URLs for code-block-tool warnings, avoiding
  invalid links like `https://rumdl.dev/jq/`
  ([#505](https://github.com/rvben/rumdl/issues/505))
- **LSP**: Plumb `source_file` through `lint()` for path-dependent rules
- **Code block tools**: Include all output lines in generic fallback
  diagnostics, providing full context from tools like `tombi`
  ([#506](https://github.com/rvben/rumdl/issues/506))

### Changed

- **Code block tools**: Classify `jq` as both linter and formatter

## [0.1.43](https://github.com/rvben/rumdl/compare/v0.1.42...v0.1.43) - 2026-03-07

### Added

- **LSP**: Add `textDocument/rename` support for markdown headings — rename a
  heading and all references to it update automatically
- **CLI**: Add `"fixed"` field to JSON output when `--fix` is active, showing
  how many issues were auto-fixed
- **CLI**: `--fix` now works with batch output formats (JSON, GitLab, SARIF,
  JUnit) instead of silently skipping fixes
  ([#498](https://github.com/rvben/rumdl/issues/498))
- **SARIF**: Add `baselineState` field to SARIF output for baseline comparison

### Fixed

- **Fix mode**: Respect inline disable comments (`<!-- rumdl-disable -->`) in
  `--fix` mode — previously, disabled rules could still apply fixes
- **MD037**: Skip HTML blocks when detecting spaces around emphasis markers,
  preventing false positives on HTML attributes containing `*` or `_`
- **MD037**: Skip inline HTML code elements (e.g., `<code>*text*</code>`) to
  prevent false positives on emphasis-like patterns inside HTML tags
- **MD042**: Skip frontmatter lines to prevent false positives on YAML keys
  that look like empty links
- **MD051**: Allow digit-starting custom anchor IDs (e.g., `{#1-intro}`)
- **MD076**: Detect inconsistent spacing when code blocks are inside list items
- **MDX**: Improve compatibility by skipping JSX/MDX content in 7 rules

### Changed

- **MD070**: Changed to opt-in rule. Its auto-fix modifies document structure
  and can cause false positives on documentation files showing code examples.
  Enable with `extend-enable = ["MD070"]`
  ([#502](https://github.com/rvben/rumdl/issues/502))
- **CLI**: Simplify fix mode output for structured formats
- Upgrade Rust toolchain from 1.91.0 to 1.94.0

### Performance

- **MD053**: Optimize link definition matching with binary search and
  forward-tracking

## [0.1.42](https://github.com/rvben/rumdl/compare/v0.1.41...v0.1.42) - 2026-03-05

### Fixed

- **MD013**: Disable code block line length checking for Rust doc comments.
  Code blocks in doc comments contain Rust code formatted by rustfmt
  (default `max_width = 100`), not prose governed by markdown line limits.
  Prose lines are still checked
  ([#486](https://github.com/rvben/rumdl/issues/486), reported by @sorairolake)

## [0.1.41](https://github.com/rvben/rumdl/compare/v0.1.40...v0.1.41) - 2026-03-05

### Fixed

- **MD013**: Skip PyMdown block content during reflow, preventing false
  semantic-line-breaks diagnostics on `/// details` blocks and their content
  ([#495](https://github.com/rvben/rumdl/issues/495), reported by @tahv)
- **MD013**: Flavor-gate attribute list detection in reflow engine so that
  `{#id .class}` syntax is only treated as atomic in MkDocs/Kramdown flavors,
  preventing incorrect wrapping behavior in standard markdown
  ([#494](https://github.com/rvben/rumdl/issues/494), reported by @sisp)
- **MD013**: Treat MkDocs attribute lists as atomic units during text reflow
  so they are never split across lines
- **MD013**: Check inline config directives across the full line range of a
  warning, fixing cases where `<!-- rumdl-disable -->` inside indented list
  items was ignored
  ([#493](https://github.com/rvben/rumdl/issues/493), reported by @sisp)
- **MD054**: Remove `BrokenLinkCallback` to fix false positives on bracket
  text like `[0]`, `[i]`, and `[key]` that are not actual markdown links
  ([#488](https://github.com/rvben/rumdl/issues/488), reported by @eread)
- **MD050**: Replace regex with pulldown-cmark parser to fix false positives
  on sequences of underscores or asterisks that are not emphasis markers
  ([#489](https://github.com/rvben/rumdl/issues/489), reported by @eread)
- **LSP**: Fix zero-length fix ranges in MD050 LSP code actions and clean up
  dead code
  ([#490](https://github.com/rvben/rumdl/issues/490), reported by @eread)
- **MD044**: Use proper byte range for LSP fix to replace flagged text instead
  of prepending to it
  ([#490](https://github.com/rvben/rumdl/issues/490), reported by @eread)
- **MD054**: Replace regex with pulldown-cmark to fix false positive on
  brackets in code spans
- **MD054**: Fix `should_skip` for autolink-only documents and nested link text
- **MD007**: Skip GFM table rows during Setext heading detection to prevent
  false negatives
- **MD007**: Adjust expected indent for MkDocs ordered list continuation lines

## [0.1.40](https://github.com/rvben/rumdl/compare/v0.1.39...v0.1.40) - 2026-03-04

### Fixed

- **MkDocs**: Support multi-line code spans inside MkDocs containers
  (admonitions, content tabs, markdown HTML) — pulldown-cmark missed these
  because it treats 4-space-indented container content as indented code blocks.
  Replaced the per-line backtick scanner with a dedent-and-reparse approach
  that handles all CommonMark edge cases including nested containers
  ([#487](https://github.com/rvben/rumdl/issues/487), reported by @stefanvanburen)
- **MD034**: Fix code span filter to use byte offsets instead of single-line
  column checks, preventing false positives for URLs and emails inside
  multi-line code spans
- **MD052**: Fix code span filter to use byte offsets, preventing false
  positives for reference links inside multi-line code spans

## [0.1.39](https://github.com/rvben/rumdl/compare/v0.1.38...v0.1.39) - 2026-03-04

### Fixed

- **Rustdoc**: Skip MD033, MD040, MD051, and MD054 for doc comment blocks to
  eliminate false positives — HTML warning blocks (`<div class="warning">`),
  unlabeled code blocks (default to Rust), rustdoc anchors (`#method.bar`),
  and shortcut intra-doc links (`[crate::module]`) are all valid rustdoc syntax
  ([#438](https://github.com/rvben/rumdl/issues/438), reported by @sorairolake)
- **Config**: Fix `include` patterns in `.rumdl.toml` not discovering `.rs`
  files — config-based include now correctly expands the file type filter to
  include Rust files alongside markdown
  ([#438](https://github.com/rvben/rumdl/issues/438), reported by @sorairolake)

## [0.1.38](https://github.com/rvben/rumdl/compare/v0.1.37...v0.1.38) - 2026-03-04

### Fixed

- **MD013**: Fixed reflow corrupting code blocks inside MkDocs admonitions
  within list items — closing fences were merged with subsequent paragraph
  text ([#485](https://github.com/rvben/rumdl/issues/485), reported by @sisp)

## [0.1.37](https://github.com/rvben/rumdl/compare/v0.1.36...v0.1.37) - 2026-03-04

### Fixed

- **MD013**: Resolve false positive for MkDocs 2-space list continuation
  indents when using `semantic-line-breaks` reflow mode. Continuation lines
  at the minimum indent were incorrectly flagged as needing reflow
  ([#484](https://github.com/rvben/rumdl/issues/484))
- **MD013**: Detect actual indent of text content for reflow output instead
  of trimming and re-indenting, which produced incorrect indentation for
  code blocks and nested structures
- **MD013**: Use correct indent threshold for code block detection, fixing
  cases where indented code blocks inside list items were incorrectly
  treated as text for reflow
- **MD028**: Make blank-line scanning functions skip-context-aware (HTML
  comments, frontmatter, code blocks) to prevent false positives on
  blockquote separators
- **MD050**: Resolve check/fix divergence for strong emphasis markers inside
  inline code in table cells
- **MD050**: Add line-level code span detection fallback for inline code
  markers in tables
- **MD051**: Handle escaped backticks correctly in `mask_pipes_in_inline_code`
  for table cell parsing
- **MD051**: Preserve underscores in code spans during GitHub anchor
  generation
- **MD054**: Skip alert/callout syntax (e.g., `[!NOTE]`) in shortcut link
  detection to avoid false positives
- **MD056**: Remove duplicate `split_row_into_cells` function, consolidate
  table cell parsing
- **Rules**: Correct CommonMark compliance and close audit gaps across
  multiple rules

### Changed

- **Dependencies**: Update all dependencies including major bumps:
  `toml` 0.9 → 1.0, `toml_edit` 0.24 → 0.25, `jsonschema` 0.37 → 0.44.
  Remove unused `rand` dev-dependency. ~80 crates updated to latest
  compatible versions
- **CI**: Update ryl-pre-commit to v0.4.0

## [0.1.36](https://github.com/rvben/rumdl/compare/v0.1.35...v0.1.36) - 2026-03-02

### Added

- **Lint**: Rust doc comment linting — `rumdl check` and `rumdl check --fix`
  now lint markdown inside `///` and `//!` doc comments in `.rs` files.
  Rules that don't apply to doc comments (MD041, MD047) are automatically
  skipped. Column numbers are remapped to the original source positions
  ([#438](https://github.com/rvben/rumdl/issues/438))

### Fixed

- **WASM**: Enable opt-in rules (like MD060) via per-rule `enabled = true`
  and `extend-enable` in WASM/Obsidian plugin configuration
  ([obsidian-rumdl#15](https://github.com/rvben/obsidian-rumdl/issues/15))
- **WASM**: Add `fixable`/`unfixable` config fields so fix scope restrictions
  work in WASM builds
- **WASM**: Set `enable_is_explicit` when `enable` is present, matching CLI
  behavior where `enable = []` means "no rules"
- **WASM**: Use canonical `MarkdownFlavor::from_str()` for flavor parsing so
  all aliases (`qmd`, `rmd`, `gfm`, `commonmark`, etc.) work in WASM

## [0.1.35](https://github.com/rvben/rumdl/compare/v0.1.34...v0.1.35) - 2026-03-02

### Added

- **LSP**: Hover preview for markdown links — hovering over a link shows a
  preview of the destination file or heading section with up to 15 lines of
  content ([#477](https://github.com/rvben/rumdl/issues/477))

### Fixed

- **MD077**: Flag and fix all continuation lines in multiline loose list
  paragraphs, not just the first line after the blank
  ([#474](https://github.com/rvben/rumdl/issues/474))
  (thanks @jlgrimes in [#475](https://github.com/rvben/rumdl/pull/475))
- **LSP**: Return incoming cross-file references when find-references is
  invoked from a target file with cursor not on a heading or link
  ([#476](https://github.com/rvben/rumdl/issues/476))
  (thanks @jlgrimes in [#478](https://github.com/rvben/rumdl/pull/478))
- **CI**: Only dispatch downstream notifications when publish steps succeed

## [0.1.34](https://github.com/rvben/rumdl/compare/v0.1.33...v0.1.34) - 2026-03-01

### Added

- **Config**: Support top-level global keys in `rumdl.toml` without requiring a
  `[global]` section header, matching [ruff.toml](https://docs.astral.sh/ruff/settings/)
  conventions. Keys like `line-length`, `disable`, `exclude`, and `respect-gitignore`
  now work at the top level. If both top-level and `[global]` keys exist, `[global]`
  takes precedence

### Fixed

- **Config**: Resolve rule name aliases in `fixable` config lists (was only resolving
  aliases for `unfixable`). Users can now write `fixable = ["trailing-spaces"]`
  instead of needing `fixable = ["MD009"]`
- **CLI**: Correct include/exclude precedence to match industry standard — `exclude`
  always wins over `include` in discovery mode, consistent with ruff, eslint, and
  markdownlint-cli

## [0.1.33](https://github.com/rvben/rumdl/compare/v0.1.32...v0.1.33) - 2026-02-28

### Added

- **CLI**: Add `--fixable` and `--unfixable` flags to control which rules are
  allowed to auto-fix. `--fixable` acts as an allowlist (only listed rules can
  fix), `--unfixable` acts as a blocklist (takes precedence). Both accept
  comma-separated rule names or aliases
  ([#472](https://github.com/rvben/rumdl/issues/472))

### Fixed

- **CLI**: Resolve rule name aliases in `fixable`/`unfixable` config lists so
  that aliases like `commands-show-output` correctly match canonical names like
  `MD014`
- **Rules**: Detect links and images inside MkDocs admonitions, content tabs,
  and markdown HTML blocks
- **Docs**: Fix incorrect MD014 documentation that claimed the rule cannot be
  auto-fixed — it removes `$` prompts from commands without output, matching
  markdownlint-cli behavior ([#473](https://github.com/rvben/rumdl/issues/473))

### Changed

- **Docs**: Add feature comparison matrix and cold start benchmarks for all 8
  comparison tools

## [0.1.32](https://github.com/rvben/rumdl/compare/v0.1.31...v0.1.32) - 2026-02-27

### Fixed

- **MD013**: Respect MkDocs 4-space list continuation indent during reflow. For
  markers shorter than 4 characters (e.g., `1.`, `-`), continuation lines are now
  indented to 4 spaces in MkDocs flavor, matching Python-Markdown requirements. This
  fixes an MD077/MD013 conflict loop where reflow produced invalid MkDocs markdown
  ([#471](https://github.com/rvben/rumdl/issues/471))
- **LSP**: Apply per-file-ignores configuration during LSP linting
- **CI**: Move mise tool install into retry loops for reliability

### Changed

- **MD046**: Expanded documentation with examples and details for unclosed code block
  detection (thanks @eread in [#470](https://github.com/rvben/rumdl/pull/470))

## [0.1.31](https://github.com/rvben/rumdl/compare/v0.1.30...v0.1.31) - 2026-02-27

### Fixed

- **MD013**: Handle MkDocs admonitions inside list items during reflow. Admonition
  headers and body content are now preserved and reflowed correctly instead of being
  treated as plain paragraph text. Body indent is derived from actual content lines
  rather than hardcoded, supporting nested admonitions
  ([#469](https://github.com/rvben/rumdl/issues/469))

## [0.1.30](https://github.com/rvben/rumdl/compare/v0.1.29...v0.1.30) - 2026-02-26

### Added

- **CLI**: `rumdl init` now supports `--preset` flag with `default`, `google`, and
  `relaxed` variants, and `--output` flag for custom file paths. The Google preset
  follows Google's developer documentation style guide; the relaxed preset disables
  noisy rules and uses consistent style detection
  ([#468](https://github.com/rvben/rumdl/issues/468))

### Fixed

- **MD076**: Blank lines required by MD031 (blanks-around-fences) or MD058
  (blanks-around-tables) inside list items are now classified as structural and
  excluded from the loose/tight consistency calculation. Previously, indented code
  blocks inside loose lists triggered false "Missing blank line between list items"
  warnings ([#461](https://github.com/rvben/rumdl/issues/461))
- **MD020**: Fix byte-offset vs character-position handling for column reporting
  with Unicode content
- **MD038**: Fix panic on CJK text by converting character positions to byte offsets
  before slicing
- **MD054**: Correct column indexing for code span detection and match range
  calculation
- **MD057**: Fix image URL byte offset calculation that used character-based offset
  as byte offset
- **MD060**: Use Unicode width for table alignment detection so CJK-heavy tables
  are recognized correctly
- **MD063**: Use sentinel value for unfound word positions to prevent false canonical
  form matches at byte offset 0
- **MD010**: Restore distinction between fenced code blocks (skip) and indented code
  blocks (flag tabs) that was lost when switching to LintContext
- **MD035**: Skip HR-style checking inside MkDocs HTML markdown blocks where `---`
  separators are used for grid cards
- **MD052**: Replace manual fenced-code-block tracking with LintContext's pre-computed
  `in_code_block` field
- **MD009**: Remove dead branch in fix replacement that could never execute
- **MD011**: Rewrite fix mode to reuse check results instead of maintaining a parallel
  implementation
- **MD025**: Use whole-word matching for section indicators to prevent false positives
  (e.g., "Indexing" matching the "index" indicator)
- **MD029**: Include `)` in quick-check early return so parenthesis-style ordered lists
  are not silently skipped
- **MD040**: Use 1-indexed line/column for config error warnings instead of invalid
  (0,0)
- **MD041**: Compute actual fix replacements in check mode instead of emitting
  empty-string placeholders that would delete content if applied
- **MD050**: Delegate HTML tag boundary check to shared method so check and fix use
  identical logic
- **MD064**: Fix `leading_spaces` calculation in reference link detection to use
  original line, not already-trimmed string
- **MD072**: Track `in_string` state when counting JSON braces/brackets so braces
  inside string values don't break nesting depth calculation
- **MD073**: Replace regex-based code span stripping with correct parser handling
  multi-backtick spans and CommonMark space-stripping rules; rewrite TOC validation
  to use count-based duplicate anchor comparison
- **MD074**: Add content-hash cache invalidation so changed `mkdocs.yml` files are
  re-validated
- **Config**: Preserve `Option` fields in schema so nullable keys are not flagged as
  unknown ([#467](https://github.com/rvben/rumdl/issues/467))

## [0.1.29](https://github.com/rvben/rumdl/compare/v0.1.28...v0.1.29) - 2026-02-25

### Added

- **MD077**: New `list-continuation-indent` rule that checks list item continuation
  lines use the correct indentation (content-aligned rather than tab-stop-aligned)
- **LSP**: Go-to-definition and find-references for markdown links, enabling
  navigation between link references and their definitions
- **LSP**: Surface code-block-tools diagnostics in server mode so language-specific
  linting errors appear in the editor
- **MD044**: Honor backtick-delimited code in HTML comments when checking proper names

### Fixed

- **MD013**: Exempt link reference definitions and standalone link/image lines from
  reflow line-length checks inside list items. Previously, these exempt lines were
  joined with other content, producing incorrect combined lengths (e.g., 160 instead
  of the actual line length) ([#466](https://github.com/rvben/rumdl/issues/466))
- **MD013**: Normalize reflow mode now checks each paragraph independently instead of
  joining all content across paragraph boundaries. Exempt paragraphs (link ref defs,
  standalone links) are preserved verbatim during reflow output
- **LSP**: Close 4 navigation gaps in go-to-definition and find-references
- **LSP**: Count fixable warnings document-wide for source.fixAll and clear config
  cache on change
- **LSP**: Create source.fixAll action for single-issue files
- **LSP**: Skip external code-block-tools on keystroke events to reduce latency
- **LSP**: Detect stale global-fallback entries in config cache so newly created
  `.rumdl.toml` files are picked up without restarting the language server
- Docs: Fix multi-paragraph list item indentation (thanks @sisp in #465)

### Changed

- **LSP**: source.fixAll code action now respects MD007 indent configuration

## [0.1.28](https://github.com/rvben/rumdl/compare/v0.1.27...v0.1.28) - 2026-02-24

### Added

- **Import**: `rumdl import` now preserves original rule aliases (e.g., `no-hard-tabs`
  instead of `MD010`) in the generated config file
  ([#460](https://github.com/rvben/rumdl/issues/460))
- **Code Block Tools**: Per-language configs now support an `enabled` field to disable
  linting/formatting for specific languages while keeping the configuration
  ([#458](https://github.com/rvben/rumdl/issues/458))

### Fixed

- **MD044**: Vale (`<!-- vale ... -->`) and remark-lint (`<!-- lint ... -->`) inline
  configuration directives are now skipped when checking proper names
  ([#456](https://github.com/rvben/rumdl/issues/456))

## [0.1.27](https://github.com/rvben/rumdl/compare/v0.1.26...v0.1.27) - 2026-02-24

### Fixed

- **MD013**: CRLF line endings are now preserved during semantic-line-breaks reflow,
  fixing false positive warnings in the LSP when editors send Windows-style line
  endings ([#459](https://github.com/rvben/rumdl/issues/459))
- **MD041**: Fix mode now correctly passes the file path to LintContext, enabling
  filename-derived title insertion (`InsertDerived`). Index and README files now
  derive their title from the parent directory name instead of "Index" or "README"
- **MD044**: YAML frontmatter values are now checked as prose while keys, delimiters,
  comments, and flow constructs are skipped. TOML frontmatter keys are also correctly
  skipped ([#448](https://github.com/rvben/rumdl/issues/448))
- **MD044**: Angle-bracket autolinks (`<https://...>`) inside HTML comments are no
  longer flagged for proper name violations. Uses CommonMark autolink pattern matching
  for all valid URI schemes ([#457](https://github.com/rvben/rumdl/issues/457))
- **MD076**: Blank lines required by MD031 (blanks-around-fences) and MD058
  (blanks-around-tables) inside list items are now recognized as structural rather
  than inter-item separators, preventing false positives in tight lists with code
  blocks, tables, or HTML blocks
  ([#455](https://github.com/rvben/rumdl/issues/455))

### Changed

- Removed unused `itertools` dependency

## [0.1.26](https://github.com/rvben/rumdl/compare/v0.1.25...v0.1.26) - 2026-02-23

### Added

- **MD076**: New rule for list item spacing — enforces consistent use of blank lines
  between list items
- **LSP**: Markdown link target completion — autocomplete file paths and headings when
  typing link destinations ([#434](https://github.com/rvben/rumdl/issues/434))
- **MD041**: Extended fix support for HTML block preamble, plain text titles, and
  directive-only documents ([#398](https://github.com/rvben/rumdl/issues/398))

### Fixed

- **MD001**: Empty ATX headings (e.g., `# ` with no text) are now preserved during
  heading level conversion instead of being deleted, fixing non-idempotent fix behavior
- **MD012**: Excess blank lines around headings are now flagged using MD022's configured
  limits, preventing conflicts between the two rules
  ([#429](https://github.com/rvben/rumdl/issues/429),
  [#449](https://github.com/rvben/rumdl/issues/449))
- **MD013**: Lines whose only content is a link or image (including in list items,
  blockquotes, and with emphasis wrappers) are now exempt from line length checks in
  non-strict mode, since they cannot be shortened
  ([#452](https://github.com/rvben/rumdl/issues/452))
- **MD013**: URLs with balanced parentheses (e.g., Wikipedia links like
  `Rust_(programming_language)`) are now correctly recognized as standalone links
- **MD013**: Ordered list task checkboxes (`1. [x] [link](url)`) are now correctly
  detected in standalone link exemption and text reflow
- **MD025**: Frontmatter `title` field is now counted as the first H1 when checking for
  single title ([#450](https://github.com/rvben/rumdl/issues/450))
- **MD044**: HTML comments are now checked for proper names by default (previously
  skipped due to config default mismatch)
  ([#446](https://github.com/rvben/rumdl/issues/446))
- **MD044**: Inline config directives (`<!-- rumdl-disable -->`,
  `<!-- markdownlint-enable -->`) are no longer flagged when the directive keyword
  matches a configured proper name
- **MD044**: YAML frontmatter keys are no longer flagged as improperly capitalized
  proper names ([#448](https://github.com/rvben/rumdl/issues/448))
- **MD052**: Added missing `default_config_section` for config validation
  ([#451](https://github.com/rvben/rumdl/issues/451))
- **MD063**: Precomposed Unicode characters (e.g., Greek `ῷ`) are no longer decomposed
  during case conversion, fixing non-idempotent fix behavior

### Changed

- **MD063**: Removed dependency on external `titlecase` crate; title case logic is now
  fully handled by the built-in implementation

- **MD013**: Refactored standalone link detection to reuse shared
  `extract_list_marker_and_content` utility, also fixing ordered list task checkbox
  handling in text reflow

## [0.1.25](https://github.com/rvben/rumdl/compare/v0.1.24...v0.1.25) - 2026-02-21

### Fixed

- **MD044**: proper names inside HTML tag attribute values (e.g. `src="..."`, `href="..."`,
  `title="..."`) are no longer flagged as incorrectly capitalized. Text content between
  tags continues to be checked as usual ([#443](https://github.com/rvben/rumdl/issues/443))

## [0.1.24](https://github.com/rvben/rumdl/compare/v0.1.23...v0.1.24) - 2026-02-20

### Fixed

- **MD013**: GitHub Flavored Markdown alert markers (`> [!NOTE]`, `> [!WARNING]`, etc.)
  are now preserved as non-wrappable boundaries during blockquote reflow — previously
  the alert type was merged with the following content line, corrupting the alert block
- **MD013**: Reflow now wraps blockquote paragraphs (including lazy continuation lines)
  in `fmt`/`check --fix`, with deterministic style preservation and LSP manual reflow
  parity ([#437](https://github.com/rvben/rumdl/issues/437))
- **MD013**: Italic and bold paragraphs that exceed the configured line length are now
  reflowed correctly; previously only plain text paragraphs were wrapped
  ([#441](https://github.com/rvben/rumdl/issues/441))
- **MD013**: GFM task list checkboxes (`[ ]`, `[x]`, `[X]`) are now preserved as
  non-wrappable marker prefix during reflow, preventing `- [ ] [long url](...)` from
  being corrupted to `- []\n  [long url](...)`
  ([#436](https://github.com/rvben/rumdl/issues/436))
- **MD013**: List continuation lines are now normalized to the canonical marker-length
  indent during reflow instead of inheriting any over-indentation from the source
  ([#439](https://github.com/rvben/rumdl/issues/439))
- **MD013**: Reflow no longer introduces double blank lines when an HTML block
  (e.g. `<details>`) captures a trailing blank line — previously this caused MD012
  violations in large documentation repos
- **MD030**: Byte offset computation for ordered list markers inside blockquotes was
  incorrect, causing fixes to insert spaces at the wrong position and be non-idempotent
- **MD044**: Names configured in `names` are no longer falsely flagged inside HTML
  attribute values when the name appears adjacent to underscores (e.g. `test_image`)
  ([#443](https://github.com/rvben/rumdl/issues/443))
- **MD048**: Fence-length disambiguation when converting between backtick and tilde
  styles now correctly handles blocks where an interior same-style sequence would
  otherwise close the outer block early under CommonMark rules; the 0–3 space indent
  limit is enforced for fence markers per CommonMark §4.5
- **CLI**: `--flavor gfm`, `--flavor github`, `--flavor commonmark`, `--flavor qmd`,
  `--flavor rmd`, and `--flavor rmarkdown` are now accepted (previously rejected by
  the argument parser despite being valid in config files)
  ([#440](https://github.com/rvben/rumdl/issues/440))
- **stdin**: Inline config directives (`<!-- rumdl-disable-next-line -->`,
  `<!-- rumdl-disable -->` / `<!-- rumdl-enable -->`, `<!-- markdownlint-disable -->`,
  etc.) are now respected when reading from stdin (`rumdl check -`); previously
  all such directives were silently ignored, causing false positives in editor
  integrations such as `nvim-lint` that pipe content via stdin
  ([#445](https://github.com/rvben/rumdl/issues/445))

## [0.1.23](https://github.com/rvben/rumdl/compare/v0.1.22...v0.1.23) - 2026-02-18

### Added

- **MD033**: Relaxed fix mode that converts HTML tags with extra attributes (e.g. `target`, `rel`, `width`, `height`) by dropping non-essential attributes during conversion. Event handler attributes (`on*`) are never dropped. Enable via config.
  ([#397](https://github.com/rvben/rumdl/issues/397))

### Fixed

- **Fix mode**: Rules depending on `ctx.source_file` (MD057, MD074) no longer silently skip validation during re-lint, preventing false "no issues found" results and exit code 0 when violations remained
  ([#435](https://github.com/rvben/rumdl/issues/435))
- **Fix coordinator**: Non-convergence now reports the conflicting rules, observed cycle path, and concrete remediation steps (unfixable/disable/config options)
- **MD012**: Blank line sequences adjacent to ATX or Setext headings are now skipped, preventing conflicts with MD022's `lines-above`/`lines-below` settings
  ([#429](https://github.com/rvben/rumdl/issues/429))
- **MD063**: Proper-name preservation now uses unicode-safe case-folding with title/sentence/all-caps handling and link text coverage
  ([#431](https://github.com/rvben/rumdl/issues/431))
- **Import**: Generated TOML output no longer has a trailing blank line
  ([#433](https://github.com/rvben/rumdl/issues/433))

## [0.1.22](https://github.com/rvben/rumdl/compare/v0.1.21...v0.1.22) - 2026-02-16

### Added

- **Config**: Per-directory configuration resolution — place `.rumdl.toml` in
  subdirectories to override settings for specific paths
- **MD075**: New rule to detect orphaned table rows and headerless pipe content
  ([#426](https://github.com/rvben/rumdl/issues/426))

### Fixed

- **MD041**: Support TOML (`+++`) and JSON (`{}`) front-matter formats alongside
  YAML when checking for title field
  ([#427](https://github.com/rvben/rumdl/issues/427), thanks @Nathan-Furnal)
- **MD054**: Match warning message with rule configuration option
  (thanks @eread in [#421](https://github.com/rvben/rumdl/pull/421))
- **Style config**: All style configuration values now use kebab-case as the
  canonical format and accept snake_case, kebab-case, and uppercase variants.
  Affected rules: MD003, MD046, MD048, MD049, MD050, MD055, MD060, MD063
  ([#428](https://github.com/rvben/rumdl/issues/428), thanks @eread)
- **Config**: Fix root detection and cross-file rule resolution for
  per-directory configs
- **MD075**: Harden orphaned-table detection edge cases

## [0.1.21](https://github.com/rvben/rumdl/compare/v0.1.20...v0.1.21) - 2026-02-14

### Added

- **CLI**: New `full` output format with ruff-style source line display showing
  offending lines with caret underlines
  ([#425](https://github.com/rvben/rumdl/issues/425))
- **GitHub Action**: Add generic `args` input for passing extra CLI flags like
  `--output-format json`
  ([#406](https://github.com/rvben/rumdl/issues/406))
- **MD060**: `loose-last-column` now caps last column width at header text width —
  body cells shorter than header are padded, longer cells extend beyond
  ([#424](https://github.com/rvben/rumdl/issues/424))

### Changed

- **CLI**: `--output-format` help text now documents all available formats with
  descriptions ([#425](https://github.com/rvben/rumdl/issues/425))

### Fixed

- **CI**: SchemaStore sync workflow now formats schema with Prettier before
  committing

## [0.1.20](https://github.com/rvben/rumdl/compare/v0.1.19...v0.1.20) - 2026-02-13

### Added

- **Config**: Add `extends` key for config file inheritance — config files can
  declare a base config to inherit from, with child settings merging on top.
  Supports relative paths, absolute paths, `~/` expansion, recursive chains
  (up to 10 levels), and circular reference detection. Works in both
  `.rumdl.toml` and `pyproject.toml` ([#390](https://github.com/rvben/rumdl/issues/390))
- **Code block tools**: Detect fenced code blocks inside MkDocs admonitions
  and tab containers ([#423](https://github.com/rvben/rumdl/issues/423))

### Fixed

- **MD013**: Detect mkdocstrings autodoc blocks regardless of flavor setting
  ([#396](https://github.com/rvben/rumdl/issues/396))
- **MD013**: Enforce strict line-length limit in semantic-line-breaks merge
  ([#414](https://github.com/rvben/rumdl/issues/414))
- **MD060**: Detect misaligned content in center/right-aligned table columns
  ([#426](https://github.com/rvben/rumdl/issues/426))

### Changed

- **Config**: `disable` now uses replace semantics (matching Ruff's `ignore`),
  giving `extend-disable` a distinct purpose as the additive variant that
  survives CLI overrides. Document the rule selection model with
  `extend-enable` / `extend-disable` in global settings

## [0.1.19](https://github.com/rvben/rumdl/compare/v0.1.18...v0.1.19) - 2026-02-13

### Added

- **Kramdown flavor**: Add kramdown/Jekyll markdown flavor support with block
  IAL (`{:.class}`, `{:#id}`), span IAL, and extension block
  (`{::comment}`, `{::nomarkdown}`, `{::options}`) detection. Enable with
  `flavor = "kramdown"` or `flavor = "jekyll"`. MD041 skips IALs and
  extension blocks as preamble; MD051 defaults to kramdown anchor style
- **Config**: Add `extend-enable` and `extend-disable` global config keys
  for additive rule activation, following Ruff's extend-select pattern.
  Five rules are now opt-in by default: MD060, MD063, MD072, MD073, MD074.
  Use `extend-enable = ["MD060"]` to enable individual opt-in rules without
  overriding the full `enable` list

### Fixed

- **MD013**: Prevent reflow from splitting autolinks (`<https://...>`) at the
  colon in URL schemes by treating them as atomic elements
  ([#416](https://github.com/rvben/rumdl/issues/416),
  [#417](https://github.com/rvben/rumdl/issues/417))
- **MD013**: Prevent reflow from splitting inside markdown link text, code
  spans, and HTML tag attributes by tracking element byte spans during
  word-wrap fallback
  ([#412](https://github.com/rvben/rumdl/issues/412),
  [#413](https://github.com/rvben/rumdl/issues/413))
- **MD013**: Thread `length-mode` (chars/visual/bytes) through all reflow
  length calculations so CJK and other wide characters are measured correctly
  ([#414](https://github.com/rvben/rumdl/issues/414))
- **MD013**: Abbreviations like `e.g.` and `i.e.` inside parentheses no longer
  trigger false sentence boundary detection in `sentence-per-line` mode
  ([#422](https://github.com/rvben/rumdl/issues/422))
- **MkDocs**: Track fenced code blocks inside admonitions to prevent false
  `in_code_block` overrides that caused reflow corruption
  ([#415](https://github.com/rvben/rumdl/issues/415))
- **MD060**: Fix table formatter idempotency bug where ATX headings containing
  pipe characters were misidentified as table rows and reformatted
- **Kramdown**: Fix self-closing extension blocks (`{::options ... /}`)
  incorrectly disabling linting for all subsequent lines
- **Kramdown**: Fix extension fence leakage causing MD022 false positives

### Changed

- **Kramdown**: Add three-layer architectural filtering for extension blocks
  (LineInfo sanitization, collection filtering, warning pipeline safety net)
  so rules automatically skip kramdown extension blocks without per-rule
  opt-in

## [0.1.18](https://github.com/rvben/rumdl/compare/v0.1.17...v0.1.18) - 2026-02-10

### Added

- **Config**: `enable = ["ALL"]` keyword to explicitly enable all rules
  (equivalent to omitting `enable`), with `disable` still applied on top
- **MD013**: In non-strict mode, suppress line-length warnings when the excess
  comes entirely from inline link/image URLs — if replacing `[text](url)` with
  `[text]` would bring the line within the limit, the warning is not raised
  ([#393](https://github.com/rvben/rumdl/issues/393))
- **MD057**: `compact-paths` config option to warn about unnecessary path
  traversal in wiki links (e.g., `../sibling` when `sibling` suffices)
  ([#391](https://github.com/rvben/rumdl/issues/391))

### Changed

- **Config**: `enable = []` now means "no rules enabled" (was incorrectly
  treated as "use defaults"). Omitting `enable` still enables all rules.
  Use `enable = ["ALL"]` to explicitly enable all rules.

### Fixed

- **MD013**: Skip mkdocstrings autodoc blocks (`::: module.Class` with indented
  YAML options) during paragraph reflow
  ([#396](https://github.com/rvben/rumdl/issues/396))
- **MD013**: Implement trailing-word replacement for non-strict mode — reflow
  now correctly handles lines where the last word pushes past the limit
- **MD044**: Skip proper name checking when link text is itself a URL (starts
  with `http://`, `https://`, or `www.`), matching markdownlint behavior
  ([#395](https://github.com/rvben/rumdl/issues/395))

## [0.1.17](https://github.com/rvben/rumdl/compare/v0.1.16...v0.1.17) - 2026-02-09

### Fixed

- **Config**: `enable = []` is now correctly treated as "use defaults" (all rules
  enabled) instead of acting as an empty allowlist that disabled all rules
- **MD013**: Preserve MkDocs admonition markers (`!!!`, `???`, `???+`) during text
  reflow instead of stripping them from continuation lines
- **MD033**: Escape regex special characters in `allowed-elements` config values —
  square brackets and other metacharacters were being interpreted as regex patterns
- **MD036**: Only flag emphasis as heading-like when it forms a standalone paragraph
  (surrounded by blank lines), matching markdownlint behavior

### Changed

- **MD045**: Made diagnostic-only — auto-fix removed because meaningful alt text
  requires human judgment. Automated placeholders derived from filenames (e.g.,
  "User Profile image") are harmful for accessibility. The rule now reports missing
  alt text without offering to fix it.
- **CI**: Pass version in pre-commit dispatch payload

## [0.1.16](https://github.com/rvben/rumdl/compare/v0.1.15...v0.1.16) - 2026-02-09

### Added

- **MD013**: `semantic-line-breaks` reflow mode (preview) — breaks lines at semantic
  boundaries using a cascading strategy: sentence boundaries first, then clause
  punctuation (`,` `;` `:` `—`), then English break-words (`and`, `or`, `but`,
  `which`, `that`, `because`, etc.), then word wrap as fallback
  ([#388](https://github.com/rvben/rumdl/issues/388))

### Fixed

- **MD013**: Fix panic on multi-byte characters (smart quotes, em dashes) in
  semantic line break sentence boundary detection
- **MD013**: Preserve element adjacency during reflow — text directly adjacent
  to shortcodes, code spans, or links (e.g., `v{{< shortcode >}}`) is no longer
  split across lines
- **MD013**: Use actual line length instead of URL-stripped length for line-length
  checks — lines were incorrectly passing when long URLs inflated the real length
- **MD013**: Preserve Quarto/Pandoc div markers (`::: {.class}`) during text reflow
  instead of reflowing them into surrounding paragraphs
- **MD001**: Track fixed heading level in `check()` for idempotent fixes — repeated
  `--fix` runs no longer produce different output for multi-level heading violations
- **MD032**: Idempotent fix for ordered non-1 list followed by unordered list
- **MD032**: Use `fix()` method in proptest and allow convergence within 3 passes
- **MD062**: Bail out when unmatched angle bracket masks closing paren, preventing
  false positive warnings on valid link syntax
- **MD009**: Strip all trailing Unicode whitespace in a single pass instead of
  handling each whitespace character separately
- **GitHub Action**: Support multiple space-separated file paths in `path` input
- **docs**: Fix YAML typo, indentation, and `--no-exclude` descriptions
  (thanks @JonathanWillitts in [#385](https://github.com/rvben/rumdl/pull/385))
- **config**: Handle markdownlint `default` key and boolean rule semantics in
  `.markdownlint.json` compatibility
  ([#389](https://github.com/rvben/rumdl/issues/389))

### Changed

- **reflow**: Extract block boundary helpers to deduplicate paragraph detection logic
- **MD001**: Extract `compute_heading_fix()` to unify check() and fix() code paths
- **docs**: Add Helix editor formatter configuration and note about built-in support
- **docs**: Add link and nav validation guide, fix MD051 cross-file documentation

## [0.1.15](https://github.com/rvben/rumdl/compare/v0.1.14...v0.1.15) - 2026-02-07

### Added

- **MD057: `relative-to-docs` option** - New config option for validating absolute
  link paths relative to a documentation root directory

### Performance

- **2.5x faster on real-world repositories** - Comprehensive performance audit and
  optimization across the core pipeline, rule implementations, and infrastructure.
  Validated against ripgrep, ruff, and rust repositories (1,832 files, 276K lines)
  with zero regressions.

  Key optimizations:
  - Switch release profile from size optimization (`opt-level = "z"`) to speed (`opt-level = 3`)
  - Zero-allocation line ending normalization for LF-only files (common case)
  - Replace `chars().nth()` O(n) calls with O(1) byte indexing for ASCII checks
  - Promote MD034 regex patterns to `LazyLock` statics (eliminated ~160K mutex cycles per 10K-line file)
  - Reduce `LineInfo` memory 79% by boxing rare struct variants (3.4MB → 720KB for 10K-line files)
  - Eliminate redundant `Vec<char>` allocation in horizontal rule detection
  - Cache debug environment variable lookups in list parser
  - Move `ListBlock` by value instead of cloning
  - Fix MD044 O(n×m) boundary checks and full-document regex scans
  - Fix MD052 repeated full-document HTML comment scans
  - Replace per-line `HashMap` cloning in `InlineConfig` with state-transition storage
  - Deduplicate `content.lines().collect()` across 48 call sites in 27 rules
  - Compute content lines once in `LintContext`, share via `ctx.raw_lines()`
  - Unify code block detection into a single pass shared with `LineIndex`
  - Eliminate redundant `InlineConfig` parsing (parse once in `LintContext`)
  - Deduplicate line offset and front matter computation during context construction
  - Add O(1) line access via pre-computed line starts in `LineIndex`
  - Lazy-initialize rule registry with `LazyLock` (eliminated 5+ redundant `all_rules()` calls)
  - Remove unused mmap code path from file reading

### Changed

- **`explain` command completeness** - Now uses the full rule registry instead of
  a manually maintained list, ensuring all rules (including MD069-MD074) are included

## [0.1.14](https://github.com/rvben/rumdl/compare/v0.1.13...v0.1.14) - 2026-02-06

### Added

- **MD074: MkDocs nav validation** - Validate that `mkdocs.yml` navigation entries
  point to existing files (requires `flavor = "mkdocs"`)
  - `not-found = "warn"` (default): Report nav entries pointing to non-existent files
  - `omitted-files = "ignore"` (default): Optionally report markdown files not in nav
  - `absolute-links = "ignore"` (default): Optionally warn about absolute paths
  - Smart handling of directory nav entries, `docs_dir` setting, and session caching

- **MD057: Absolute links configuration** - New `absolute-links` config option
  for controlling how absolute link paths are handled

- **MkDocs flavor: Extension-aware support** - Recognize Python-Markdown and
  pymdown-extensions syntax to prevent false positives
  - Python-Markdown anchor style (`{#custom-id}` header attributes)
  - Unified PyMdown markup detection with span-based architecture

### Fixed

- **Tables in list items lose indentation** ([#383](https://github.com/rvben/rumdl/issues/383))
  - `rumdl fmt` now preserves indentation for tables on list continuation lines
  - Stack-based list context tracking handles nested lists, mixed ordered/unordered,
    and respects CommonMark code block boundaries

- **MD065: Fix idempotency for consecutive horizontal rules** - Running `--fix`
  twice on consecutive `---` rules no longer produces different output

- **MD032: Fix idempotency for ordered-non-1 items with code fences** - Fix mode
  no longer produces different output on repeated runs for this edge case

### Changed

- **Codebase modularization** - Major internal restructuring for maintainability
  - LSP server extracted into configuration, completion, and linting submodules
  - File processor extracted into module directory with 3 submodules
  - Config extracted into module directory with 8 submodules
  - CLI extracted into commands directory with separate command handlers
  - LintContext extracted into module directory with 8 submodules

## [0.1.13](https://github.com/rvben/rumdl/compare/v0.1.12...v0.1.13) - 2026-02-05

### Added

- **LSP: Code block language completion** - Autocomplete fenced code block languages
  - Type ` ``` ` and press Ctrl+Space for language suggestions
  - Includes 100+ languages from GitHub Linguist
  - Added documentation in [docs/lsp.md](docs/lsp.md)

- **MD041: Opt-in auto-fix** - Add missing first-line heading with `--fix`
  - Disabled by default to prevent unwanted changes
  - Enable with `fix = true` in MD041 config
  - Uses document title or filename as heading text

- **MD040: GitHub Linguist integration** - Normalize code block languages
  - Recognizes language aliases (e.g., `py` → `python`)
  - Uses GitHub Linguist database for accurate normalization

- **Code Block Tools: Additional built-in tools**
  - Added djlint (Jinja/HTML), beautysh (bash), tombi (TOML), oxfmt (Jinja)
  - 35 total built-in tool definitions

- **Code Block Tools: Configurable missing tool handling**
  - `on-missing-language-definition`: What to do when language has no tools (`skip`, `warn`, `fail`)
  - `on-missing-tool-binary`: What to do when tool binary not found (`skip`, `warn`, `fail`)

- **MkDocs: PyMdown Blocks support** - Recognize PyMdown extension syntax
  - Supports `/// note`, `/// warning`, `/// details` and other block types

- **npm: CLI distribution** - Install via npm/npx
  - `npx rumdl check .` - Run without global install
  - Platform-specific packages for macOS, Linux, Windows

### Fixed

- **Code Block Tools: Embedded markdown linting is now opt-in** ([#380](https://github.com/rvben/rumdl/issues/380))
  - Linting markdown inside code blocks was unexpectedly enabled by default
  - Now requires explicit `[code-block-tools.languages.md]` configuration

- **MD040: Skip disabled lines when computing preferred labels**
  - Fixed incorrect suggestions when some code blocks are disabled

- **Schema: Use standard integer type for timeout field** ([#374](https://github.com/rvben/rumdl/issues/374))
  - Fixed JSON Schema validation in editors

## [0.1.12](https://github.com/rvben/rumdl/compare/v0.1.11...v0.1.12) - 2026-02-04

### Added

- **Code Block Tools [preview]** - Run external linters and formatters on fenced code blocks ([#331](https://github.com/rvben/rumdl/issues/331))
  - `rumdl check`: Run configured linters (ruff, shellcheck, eslint, etc.) on code blocks
  - `rumdl check --fix`: Run configured formatters (ruff, prettier, shfmt, etc.) to auto-format code blocks
  - 31 built-in tool definitions with support for custom tools
  - Language resolution via GitHub Linguist aliases (e.g., `py` → `python`, `bash` → `shell`)
  - Configurable error handling per language (`fail`, `warn`, `skip`)
  - See [docs/code-block-tools.md](docs/code-block-tools.md) for configuration guide

- **MD018: Per-rule magiclink configuration** - Control whether `magiclink` syntax is recognized per rule
  - Add `magiclink = true` to MD018 config to skip email-like syntax

- **MD033: Auto-fix for `<a>` and `<img>` tags** - Convert simple HTML links and images to Markdown
  - `<a href="url">text</a>` → `[text](url)`
  - `<img src="url" alt="text">` → `![text](url)`
  - Requires `fix = true` in MD033 config (disabled by default)

- **MkDocs: Support for markdown-enabled HTML blocks** - Properly handle `<div markdown>` grid cards and similar patterns
  - Supports 10 HTML5 sectioning elements (div, section, article, aside, details, figure, footer, header, main, nav)
  - MD030 and MD035 now skip content inside markdown-enabled HTML blocks
  - Added `skip_mkdocs_html_markdown()` filter to filtered_lines API

### Fixed

- **MD013: Prevent infinite loop in MkDocs admonition reflow** - Fixed edge case causing reflow to hang on certain admonition content

- **Config: Remove deprecated MD002 from example** - `rumdl.toml.example` no longer includes deprecated rules

### Changed

- **Config: Compact inline table syntax in example** - `rumdl.toml.example` now uses more readable inline tables for code-block-tools

## [0.1.11](https://github.com/rvben/rumdl/compare/v0.1.10...v0.1.11) - 2026-02-03

### Added

- **CI: Automated SchemaStore sync workflow** - Schema updates are now automatically synced to SchemaStore on release

### Fixed

- **MD044: Check proper names in link text, image alt text, and WikiLinks** ([#369](https://github.com/rvben/rumdl/issues/369))
  - Previously only checked regular text and YAML front matter
  - Now also checks `[link text](url)`, `![alt text](url)`, and `[[WikiLinks]]`

- **Schema: Remove non-standard 'uint' format** ([#368](https://github.com/rvben/rumdl/issues/368))
  - Fixed JSON Schema validation errors in editors when using `flavor = "obsidian"`
  - Schema now uses standard `integer` with `minimum: 0` instead of non-standard `uint` format

## [0.1.10](https://github.com/rvben/rumdl/compare/v0.1.9...v0.1.10) - 2026-02-02

### Added

- **Obsidian flavor support** - New markdown flavor for Obsidian-specific syntax
  - Tags (`#my-tag`) - Not flagged as missing heading space (MD018)
  - Callouts (`> [!NOTE]`) - Recognized as valid blockquotes
  - Highlights (`==text==`) - Not flagged as spacing issues
  - Comments (`%%comment%%`) - Content inside is skipped by all rules
  - Extended checkboxes (`- [/]`, `- [-]`, `- [>]`) - Recognized as valid task items
  - Dataview fields (`field:: value`) - Not flagged as consecutive spaces
  - Templater syntax (`<% code %>`) - Recognized as template syntax
  - Block references (`^block-id`) - Not flagged

- **WASM: Obsidian flavor support** - Use `flavor: 'obsidian'` in Linter config
  - Enables Obsidian-specific syntax recognition in browser/plugin contexts

- **WASM: Rule-specific configuration** - Pass rule configs to Linter constructor
  - Example: `new Linter({ 'MD013': { 'line-length': 120 } })`

### Fixed

- **MD041: Skip MkDocs anchor lines** - Lines starting with `[](){#id}` are now skipped when checking for first-line heading

## [0.1.9](https://github.com/rvben/rumdl/compare/v0.1.8...v0.1.9) - 2026-02-01

### Fixed

- **MD033: Don't remove HTML tags that can't be converted to Markdown**
  - Previously, auto-fix would destructively remove tags like `<img>`, `<span>`, and `<div>`
  - Now only safe fixable tags (`em`, `i`, `strong`, `b`, `code`, `br`, `hr`) are converted
  - All other HTML tags are left unchanged as expected

- **Fix mode: Respect per-file-flavor configuration**
  - `rumdl check --fix` now correctly uses per-file flavor settings from `[per-file-flavor]`
  - Previously used global flavor instead of file-specific flavor during fix coordination

## [0.1.8](https://github.com/rvben/rumdl/compare/v0.1.7...v0.1.8) - 2026-01-31

### Added

- **Inline config: Automatic support for all rules** ([#364](https://github.com/rvben/rumdl/issues/364))
  - All rules now automatically support inline configuration via `<!-- rumdl-configure-file -->` comments
  - Engine-level implementation ensures consistent behavior across rules
  - Added `get_effective_config` helper for inline config support

- **MD033: Opt-in auto-fix for inline HTML conversion**
  - New `fix = true` option enables auto-fix (disabled by default)
  - Converts simple inline HTML to Markdown equivalents
  - Conservative approach: only fixes clear-cut cases

- **MD036: Opt-in auto-fix for emphasis-as-heading**
  - New `fix = true` option enables auto-fix (disabled by default)
  - Converts emphasis-only paragraphs to proper headings

- **Test: Comprehensive MkDocs extension regression tests**
  - Added 197 tests across 20 modules for MkDocs flavor
  - Covers admonitions, content tabs, mkdocstrings, keys, snippets, math, and more
  - Tests edge cases, cross-flavor comparison, fix preservation, and malformed syntax

### Fixed

- **MD013: Preserve MkDocs admonition and tab content during reflow** ([#361](https://github.com/rvben/rumdl/issues/361))
  - Reflow now preserves required indentation inside MkDocs containers
  - Admonition content no longer incorrectly converted to fenced code blocks
  - Content tabs (`=== "Tab"`) properly handled during line wrapping

- **MD013: Prevent whitespace accumulation in sentence-per-line reflow** ([#360](https://github.com/rvben/rumdl/issues/360))
  - Fixed infinite loop causing "failed to converge after 100 iterations" error
  - Sentence-per-line mode now produces stable, idempotent output

- **MD064: Support inline configure-file comments** ([#364](https://github.com/rvben/rumdl/issues/364))
  - `allow-sentence-double-space` now works with inline HTML config comments
  - Sentences ending with markup (`` `code`. ``) now correctly recognized

## [0.1.7](https://github.com/rvben/rumdl/compare/v0.1.6...v0.1.7) - 2026-01-30

### Added

- **MD060: Loose last column option** ([#356](https://github.com/rvben/rumdl/issues/356))
  - `loose-last-column = true` skips padding the last column in body rows
  - Keeps tables compact while maintaining alignment for other columns
  - Useful for tables with variable-length description columns
  - (thanks @Ravlen for the suggestion)

- **MD060: Separate header/body alignment** ([#348](https://github.com/rvben/rumdl/issues/348))
  - `column-align-header` controls alignment for the header row only
  - `column-align-body` controls alignment for body rows only
  - Existing `column-align` remains as fallback for both
  - (thanks @pygarap for the suggestion)

- **MD018: MagicLink support in MkDocs flavor** ([#355](https://github.com/rvben/rumdl/issues/355))
  - When using `flavor = "mkdocs"`, MD018 skips PyMdown MagicLink-style issue references
  - `#10` and `#123` at the start of lines are not flagged as malformed headings
  - Non-numeric patterns like `#Summary` are still flagged correctly
  - (thanks @kattni for the suggestion)

### Changed

- **Docs: Add MD073 to opt-in rules table**
  - MD073 (TOC validation) now listed in the opt-in rules section of docs/RULES.md

- **Release: Add SchemaStore update reminder**
  - `verify-release-ready.sh` now warns when `rumdl.schema.json` has changed
  - Reminds to submit a PR to SchemaStore after releasing

- **Release: Add opt-in rules documentation check**
  - `verify-release-ready.sh` verifies all opt-in rules are documented in docs/RULES.md
  - Prevents forgetting to document new opt-in rules

- **Release: Add config validation check**
  - `verify-release-ready.sh` now tests all rule config options for validation warnings
  - Catches schema bugs where valid options show "Unknown option" warnings

### Fixed

- **MD060: Fix config validation warnings for optional alignment options**
  - `column-align-header` and `column-align-body` no longer show "Unknown option" warnings
  - Schema now explicitly includes all valid config keys

- **MD073: Add missing indent option to config schema**
  - `indent` option was accepted but not in the validation schema

- **CLI: Remove noisy hints from completions command**
  - Shell completion output is now cleaner without installation hints in the generated script

## [0.1.6](https://github.com/rvben/rumdl/compare/v0.1.5...v0.1.6) - 2026-01-29

### Added

- **CLI: Shell completions subcommand** ([#327](https://github.com/rvben/rumdl/issues/327))
  - `rumdl completions <shell>` generates shell completions for bash, zsh, fish, powershell, and elvish
  - Auto-detects current shell and provides installation hints
  - (thanks @tpoliaw in [#333](https://github.com/rvben/rumdl/pull/333))

- **CLI: Static rules.json for tooling integration** ([#351](https://github.com/rvben/rumdl/issues/351))
  - Rule metadata now available at `https://raw.githubusercontent.com/rvben/rumdl/main/rules.json`
  - Enables external tools (Alfred workflows, etc.) to access rule data without installing rumdl
  - Release verification ensures rules.json stays in sync

### Fixed

- **MD073: Read indent config from MD007 by default** ([#353](https://github.com/rvben/rumdl/issues/353))
  - TOC indentation now respects MD007's `indent` setting automatically
  - Can be overridden with explicit `[MD073] indent = N`

## [0.1.5](https://github.com/rvben/rumdl/compare/v0.1.4...v0.1.5) - 2026-01-29

### Added

- **CLI: JSON output for rule metadata** ([#351](https://github.com/rvben/rumdl/issues/351))
  - `rumdl rule -o json` exports all rule data as JSON
  - `rumdl rule -o json-lines` for streaming/piping (one JSON object per line)
  - Filter options: `--fixable` (`-f`), `--category` (`-c`)
  - `--list-categories` shows available categories with rule counts
  - `--explain` includes full documentation in output
  - JSON includes: code, name, aliases, summary, category, fix_availability, url

### Fixed

- **MD073: Validate TOC entry indentation matches heading levels** ([#353](https://github.com/rvben/rumdl/issues/353))
  - TOC entries must now have correct indentation relative to heading depth
  - Example: H2 entries need 2-space indent, H3 entries need 4-space indent

- **CLI: Correctly count fixable issues** ([#349](https://github.com/rvben/rumdl/issues/349))
  - "Run `rumdl fmt` to fix N issues" message now uses capability-based counting
  - Previously could show fixable count for rules that don't actually auto-fix

- **CLI: Correctly count files modified by fmt** ([#347](https://github.com/rvben/rumdl/issues/347))
  - Summary now shows actual number of modified files, not just files with issues

### Changed

- **Docs: Update all documentation URLs to rumdl.dev** ([#352](https://github.com/rvben/rumdl/issues/352))
  - LSP code actions now link to rumdl.dev instead of GitHub
  - Rule URLs in JSON output point to rumdl.dev

## [0.1.4](https://github.com/rvben/rumdl/compare/v0.1.3...v0.1.4) - 2026-01-28

### Changed

- **MD073: Simplified to marker-based TOC detection only** ([#332](https://github.com/rvben/rumdl/issues/332))
  - Removed heading-based TOC detection (~200 lines of code)
  - Now only supports `<!-- toc -->...<!-- tocstop -->` markers
  - Ensures consistent detect/fix behavior - only validates TOCs users explicitly mark
  - Rule is now opt-in: disabled by default, enable with `[MD073] enabled = true`

### Fixed

- **Rules: Call should_skip() in linting engine for opt-in rules**
  - Opt-in rules (like MD073) now correctly skip when disabled
  - Previously, rules had to check skip internally which caused inconsistent behavior
  - Architectural fix affects all rules with opt-in behavior

- **MD073: Fix HTML anchor handling in heading ID generation**
  - Headings with `<a name="..."></a>` anchors now correctly extract the anchor ID
  - Centralized fix in `header_id_utils.rs` benefits all anchor-related functionality

- **MD032: Fix should_skip() to detect ordered lists**
  - `likely_has_lists()` only checked for unordered markers (`*`, `-`, `+`)
  - Ordered lists (e.g., `1. item`) were incorrectly skipped
  - Now uses pre-computed `list_blocks` which includes all list types

## [0.1.3](https://github.com/rvben/rumdl/compare/v0.1.2...v0.1.3) - 2026-01-28

### Added

- **MD073: Table of Contents validation rule**
  - Validates TOC entries match actual document headings
  - Detects missing, extra, misordered, and misnamed TOC entries
  - Supports multiple anchor styles: GitHub, GitLab, Markdownlint, VSCode
  - Configurable: `toc-heading`, `anchor-style`, `case-sensitive`

### Fixed

- **MD064: Recognize sentence endings after markdown inline elements** ([#345](https://github.com/rvben/rumdl/issues/345))
  - `allow-sentence-double-space` now works with sentences ending in inline code, emphasis, bold, strikethrough, and other markdown elements
  - Example: `` `code`.  Next sentence `` no longer flags a false positive

## [0.1.2](https://github.com/rvben/rumdl/compare/v0.1.1...v0.1.2) - 2026-01-27

### Fixed

- **LSP: Only auto-fix on manual saves, not autosave** ([#340](https://github.com/rvben/rumdl/issues/340))
  - Prevents unwanted fixes when VS Code autosaves in the background
  - Auto-fix now only triggers on explicit Cmd+S / Ctrl+S saves

- **MD032: Add auto-fix for lazy continuation lines** ([#342](https://github.com/rvben/rumdl/issues/342))
  - When `allow-lazy-continuation = false`, lazy continuation lines now get proper indentation
  - Detects all inline formatting at line start (emphasis, strong, strikethrough, links, images, code)
  - Handles nested lists, blockquotes, and nested blockquotes correctly

- **MD037: Fix range calculation for emphasis spacing** ([#343](https://github.com/rvben/rumdl/pull/343)) (thanks @kachick)
  - Fix ranges are now stored as absolute positions, preventing double-adjustment in fix mode

### Added

- **Test: Smoke test profile for package managers** ([#341](https://github.com/rvben/rumdl/pull/341)) (thanks @kachick)
  - `make test-smoke` runs stable tests excluding flaky proptest/stress tests
  - Useful for Nix and other package managers requiring deterministic test runs

## [0.1.1](https://github.com/rvben/rumdl/compare/v0.1.0...v0.1.1) - 2026-01-26

### Fixed

- **MD013: Preserve MkDocs snippet delimiters during reflow** ([#338](https://github.com/rvben/rumdl/issues/338))
  - `-8<-` and `--8<--` delimiters now stay on their own lines when reflowing list items
  - Prevents MkDocs Snippets extension syntax from being corrupted

- **MD013: Detect same-line closing tags for script/style elements** ([#339](https://github.com/rvben/rumdl/issues/339))
  - Self-closing tags like `<script src="..."></script>` no longer cause subsequent lines to be skipped
  - Lines after inline script/style tags are now properly checked for line length

- **MD013: Improve reflow handling for config and MkDocs syntax** ([#335](https://github.com/rvben/rumdl/issues/335), [#337](https://github.com/rvben/rumdl/issues/337))
  - Recognize `abbreviations` config option (was showing "unknown option" error)
  - Preserve attrlist syntax `{: .class }` on its own line during reflow

- **MD013: Require space after period for numbered list detection** ([#336](https://github.com/rvben/rumdl/issues/336))
  - Prevents "failed to converge after 100 iterations" error on certain inputs
  - Version numbers like `1.2.3` no longer mistakenly detected as list items

- **MD013: Handle email autolinks correctly**
  - Email addresses in angle brackets (e.g., `<user@example.com>`) no longer break HTML tag extraction

- **MD005/MD030: Use blockquote-aware indent calculation**
  - List continuation detection now correctly handles blockquote prefixes
  - Multi-line list item detection accounts for blockquote nesting

### Changed

- **Shared blockquote utilities for indent calculation**
  - Centralized logic for calculating indentation within blockquotes
  - Improves consistency across MD005, MD030, and MD032 rules

## [0.1.0](https://github.com/rvben/rumdl/compare/v0.0.224...v0.1.0) - 2026-01-23

### 🎉 First Stable Release

rumdl reaches production-ready status after validation against 99,291 markdown files
across 51 popular repositories (kubernetes, react, vscode, rust-lang, tensorflow, and more)
with **zero false positives detected**.

### Added

- **CLI: `fmt --check` flag for CI usage**
  - Returns non-zero exit code if files would be modified
  - Enables dry-run formatting checks in CI pipelines

- **Fuzz testing infrastructure**
  - Fix idempotency fuzzer verifies fixes don't oscillate
  - Run with `make fuzz` (requires nightly Rust)

### Fixed

- **MD032: Single-pass idempotency for list blank lines**
  - Fixes edge case where multiple fix passes could produce different results

- **MD050: Correct byte range for fix replacement**
  - Fixes auto-fix for strong emphasis style in certain edge cases

### Changed

- **README: Added "Used By" section** with notable projects using rumdl
- **README: Updated SchemaStore section** to reflect current status

## [0.0.224](https://github.com/rvben/rumdl/compare/v0.0.223...v0.0.224) - 2026-01-22

### Added

- **GitHub Action: `fail-on-error` and `output-file` inputs** ([#324](https://github.com/rvben/rumdl/issues/324), [#325](https://github.com/rvben/rumdl/issues/325))
  - `fail-on-error`: Control whether the workflow fails on violations (default: `true`)
  - `output-file`: Write lint results to a file for use in subsequent steps

- **LSP: `source.fixAll.rumdl` code action for fix-on-save**
  - Enables VS Code's "Fix All on Save" feature for rumdl
  - Configure with `editor.codeActionsOnSave: { "source.fixAll.rumdl": "explicit" }`

## [0.0.223](https://github.com/rvben/rumdl/compare/v0.0.222...v0.0.223) - 2026-01-21

### Added

- **MD060: `column-align` option for table cell text alignment** ([#317](https://github.com/rvben/rumdl/issues/317))
  - Options: `left`, `center`, `right` to force alignment for all columns
  - Complements existing table formatting rules

- **Documentation site** ([rumdl.dev](https://rumdl.dev))
  - Rule documentation with examples and configuration guides

### Fixed

- **Embedded markdown respects per-file-ignores and inline config**
  - Both `rumdl check` and `rumdl fmt` now honor `<!-- rumdl-disable -->` comments
  - Per-file-ignores configuration applies to embedded markdown blocks

- **Fix mode re-lint uses filtered rules** ([#319](https://github.com/rvben/rumdl/issues/319))
  - After applying fixes, re-linting respects per-file-ignores and inline config

- **MD030: Auto-fix applies custom spacing config** ([#318](https://github.com/rvben/rumdl/issues/318))
  - Custom `ul_single`, `ol_single`, etc. values now applied during fix

### Changed

- **Documentation improvements**
  - Fixed MD051 location in RULES.md tables (thanks @Ravlen in #315)
  - Added Flavors section to README (closes #316)
  - Added Discord server link to issue templates (thanks @pygarap in #321)

## [0.0.222](https://github.com/rvben/rumdl/compare/v0.0.221...v0.0.222) - 2026-01-20

### Fixed

- **MD018: Comprehensive false positive fixes** ([#314](https://github.com/rvben/rumdl/issues/314))
  - Skip content inside HTML comments (e.g., Jupyter cell markers `#%%`)
  - Skip indented patterns to match markdownlint behavior
  - Skip YAML comments inside frontmatter
  - Flag all malformed headings at line start

- **Tables inside list items** ([#314](https://github.com/rvben/rumdl/issues/314))
  - Tables embedded in list items are now detected, linted, and formatted correctly
  - Validate delimiter indentation for list-table detection

- **MD009: Correct 1-indexed column in ASCII path**
  - Column numbers in diagnostics now match editor positions

- **Schema: Include all flavor aliases** ([#312](https://github.com/rvben/rumdl/issues/312))
  - Added `gfm`, `github`, `commonmark`, `qmd`, `rmd`, `rmarkdown` to schema
  - JSON schema now matches documentation

- **CLI: Prevent duplicate config and use canonical rule list**
  - Fixes edge case where config could be loaded multiple times

### Performance

- **Optimize code detection and cache hash computation**
  - Faster detection of code blocks and spans

- **Cache per-file globsets**
  - Significant speedup for rules using file-specific patterns

## [0.0.221](https://github.com/rvben/rumdl/compare/v0.0.220...v0.0.221) - 2026-01-18

### Added

- **Embedded markdown linting in fenced code blocks**
  - Lint markdown content inside ` ```markdown ` code blocks
  - Provides lint warnings for markdown examples in documentation
  - Auto-fix support formats embedded markdown preserving code fence indentation

### Fixed

- **MD064: Remove `max-consecutive-spaces` config, improve sentence detection**
  - Removed conceptually inconsistent `max-consecutive-spaces` option
  - Share sentence detection logic with text reflow (DRY)
  - Add proper abbreviation detection (Dr., Prof., e.g., i.e., Mr., Mrs.)
  - Add CJK sentence-ending punctuation support (。, ！, ？)
  - Fix UTF-8 byte boundary handling for multi-byte characters

- **MD055/MD056: Handle tables inside blockquotes in fix mode**
  - Tables within blockquotes now preserve `> ` prefix when fixed
  - Pipe style and column count fixes work correctly in nested contexts

- **MD060: Improve alignment detection for CJK and delimiter styles**
  - Better handling of CJK character widths in table alignment
  - Improved delimiter row style detection

- **MD069: Respect inline disable comments in fix mode**
  - `<!-- markdownlint-disable MD069 -->` now properly prevents fixes
  - Exposed inline config checks for rule disable detection

- **MD058/MD065: Recognize blockquote continuation lines as blank**
  - Lines with only `>` are now treated as blank for table separation rules
  - Fixes false positives in blockquoted content

- **Text reflow: Recognize sentence boundaries with quotation marks**
  - Sentences ending with closing quotes (`.\"`, `!\"`, `?\"`) now detected correctly
  - Supports both straight and curly quotation marks

### Changed

- **Refactored sentence detection into shared module**
  - New `sentence_utils` module provides reusable sentence boundary detection
  - Used by both MD064 (consecutive spaces) and text reflow (MD013)
  - Reduces code duplication by ~100 lines

## [0.0.220](https://github.com/rvben/rumdl/compare/v0.0.219...v0.0.220) - 2026-01-17

### Added

- **`RUMDL_OUTPUT_FORMAT` environment variable** ([#297](https://github.com/rvben/rumdl/issues/297))
  - Override output format in CI/CD without modifying config files
  - Precedence: CLI flag → env var → config → default
  - Example: `RUMDL_OUTPUT_FORMAT=github rumdl check .`

### Fixed

- **MD050: Skip math blocks to avoid false positives in Quarto**
  - LaTeX subscripts (`x_1`) and exponentiation (`a**b`) were incorrectly flagged as strong emphasis
  - Now correctly skips content inside `$$...$$` math blocks

### Changed

- **Documentation: Clarify CommonMark 0.31.2 spec version** ([#298](https://github.com/rvben/rumdl/issues/298))
  - Explicitly document that rumdl uses CommonMark 0.31.2 via pulldown-cmark
  - Clarify that `standard` flavor includes GFM extensions (tables, task lists, strikethrough, autolinks)
  - Document `commonmark` as alias for `standard`, `github` as alias for `gfm`
  - Add `output-format` setting documentation with all 12 available formats

## [0.0.219](https://github.com/rvben/rumdl/compare/v0.0.218...v0.0.219) - 2026-01-17

### Added

- **Comprehensive markdown flavor support**
  - **GFM flavor**: Security-sensitive HTML tag detection in MD033, extended autolinks including `xmpp:` protocol in MD034
  - **MkDocs flavor**: mkdocstrings block support, extended markdown syntax (keys `[[Ctrl]]`, caret `^^sup^^`, mark `==highlight==`, ins `++inserted++`, tilde `~sub~`)
  - **MDX flavor**: JSX attribute detection (`className`, `htmlFor`, `onClick`, etc.), JSX expression handling, ESM import/export support
  - **Quarto flavor**: Pandoc citation syntax (`@ref`, `[@ref]`), shortcode detection (`{{< >}}`), div blocks and callouts (`::: {.callout-*}`), math block handling for emphasis rules

- **Comprehensive UTF-8 stress tests**
  - Systematic testing of all rules against 11 scripts (Bengali, Arabic, Chinese, Japanese, Korean, Thai, Hindi, Russian, Greek, Emoji, ZWJ sequences)
  - Tests for check(), fix(), and fix range character boundaries
  - Catches UTF-8 panics before they reach production

### Fixed

- **MD034: UTF-8 panic with multi-byte text before emails**
  - Fixed crash when email follows Bengali, Chinese, Arabic, or other multi-byte UTF-8 text
  - The `xmpp:` prefix check was slicing at invalid character boundaries
  - Discovered during testing against kubernetes/website

- **MD031: Blank line detection after MkDocs admonition blocks**
  - Corrected blank line requirements after admonition content

- **MkDocs: Nested admonition handling**
  - Implemented stack-based detection for properly nested admonitions

### Changed

- **Documentation: Split flavor docs into separate files**
  - `docs/flavors.md` is now a concise overview with links
  - Each flavor has its own file: `docs/flavors/standard.md`, `gfm.md`, `mkdocs.md`, `mdx.md`, `quarto.md`
  - Easier to find, reference, and maintain flavor-specific documentation

## [0.0.218](https://github.com/rvben/rumdl/compare/v0.0.217...v0.0.218) - 2026-01-15

### Added

- **Style Guide Preset examples**
  - Google Markdown style guide config (`examples/google-style.toml`)
  - Prettier-compatible markdown config (`examples/prettier-style.toml`)

### Fixed

- **MD032: Eliminate false positives on real-world repos**
  - Tested against Rust Book (478 files) and MDN Content (14,100 files) with zero false positives
  - Treat HTML comments as transparent for blank line checks
  - Skip blank line warning when exiting blockquotes (boundary provides separation)
  - Handle prose numbered items like "Chapter 19." (sentence continuation detection)
  - Fix lazy continuation for code span continuations and nested sublists
  - Remove incorrect uppercase heuristic that was closing lists prematurely

- **Config: Correct rule alias mappings**
  - Add `descriptive-link-text` alias for MD059
  - Fix `table-cell-alignment` alias to map to MD060 (was incorrectly MD059)

- **Config: Warn on per-file-ignores patterns with commas**
  - Detects when patterns contain commas without braces
  - Suggests correct glob syntax: `{*.md,*.txt}` instead of `*.md,*.txt`

## [0.0.217](https://github.com/rvben/rumdl/compare/v0.0.216...v0.0.217) - 2026-01-14

### Added

- **MD064: `max-consecutive-spaces` config option** (fixes #294)
  - New option to allow configurable consecutive space threshold
  - `max-consecutive-spaces = 2` allows traditional two-space sentence spacing
  - Default remains `1` (flags any 2+ consecutive spaces)

- **Comprehensive Markdown flavor documentation**
  - New `docs/flavors.md` with detailed flavor support guide
  - Coverage of MkDocs, MDX, Quarto, GitHub, and Standard flavors

### Fixed

- **MD032: Detect lazy continuation in nested lists** (fixes #295)
  - Lazy continuation lines in nested lists are now correctly identified
  - Uses `content_column` from `ListItemInfo` to calculate proper indent threshold

- **MD032: Detect blockquote level changes as list breaks**
  - Lines with different blockquote nesting levels now properly break lists
  - Prevents false positives when list items span blockquote boundaries

- **MD033: Calculate correct end_line for multiline HTML tags**
  - HTML tags spanning multiple lines now report accurate end positions
  - Improves LSP diagnostic highlighting for multiline HTML elements

- **Config warnings show relative paths instead of absolute** (fixes #291)
  - Config warning messages now use project-relative paths
  - Makes error messages cleaner and more portable

- **Core correctness and performance improvements**
  - Various fixes for edge cases in line processing
  - Performance optimizations in lint context creation

### Community

- Opened official Discord server for the rumdl community (thanks @pygarap for the suggestion in #281)
  - Join at https://discord.gg/ADTJFSFUyn
  - Channels: #general, #announcements, #help, #development
  - Release notifications automatically posted via GitHub webhook

## [0.0.216](https://github.com/rvben/rumdl/compare/v0.0.215...v0.0.216) - 2026-01-13

### Added

- **MD072: Custom key order for frontmatter sorting** (fixes #290)
  - New `key-order` config option to define preferred key ordering
  - Keys in the order list appear first, unlisted keys sort alphabetically after
  - Example: `key-order = ["title", "date", "author"]` puts title first

### Fixed

- **MD060: Preserve blockquote prefix when formatting tables**
  - Tables inside blockquotes (e.g., `> | A | B |`) now correctly preserve the prefix
  - Supports nested blockquotes (`>>`, `>>>`) with proper prefix preservation
  - Works with all formatting styles (aligned, compact, tight)

- **MD057: Skip link patterns inside LaTeX math spans** (fixes #289)
  - Link-like patterns inside `$...$` or `$$...$$` are no longer flagged as broken links
  - Prevents false positives from LaTeX commands that resemble markdown links

- **MD030: Skip empty marker lines without content** (fixes #288)
  - Lines with only a list marker (no content) are now skipped
  - Prevents incorrect warnings about spacing on empty list items

- **MD031/MD032/MD058/MD065: Auto-fix preserves nested blockquote prefix** (fixes #268)
  - When inserting blank lines in blockquotes, the blockquote prefix is now preserved
  - Works correctly with nested blockquotes (`>>`, `>>>`)
  - Blank blockquote lines use `>` without trailing space (per markdownlint-cli)

- **MD005/MD007: Prevent oscillation between rules**
  - Ordered and unordered list items are now tracked in separate groups
  - Fixes cases where MD005 and MD007 would fight over indentation

## [0.0.215](https://github.com/rvben/rumdl/compare/v0.0.214...v0.0.215) - 2026-01-12

### Fixed

- **MD057: Exclude footnote definitions from relative link checking** (fixes #286)
  - Footnote definitions (`[^id]: content`) were incorrectly parsed as reference link definitions
  - This caused MD057 to treat footnote content as URLs (e.g., `[^1]: [link](https://example.com)` was flagged as broken link)
  - Footnotes are now correctly identified and excluded from reference definition parsing
  - Also benefits MD053 (unused reference definitions) which uses the same parsing

- **MD005: Auto-fix preserves blockquote prefix** (fixes #268)
  - When fixing list indentation inside blockquotes, the `>` prefix is now preserved
  - Previously, auto-fix could break blockquote structure

## [0.0.214](https://github.com/rvben/rumdl/compare/v0.0.213...v0.0.214) - 2026-01-11

### Added

- **Per-file flavor configuration** (fixes #283)
  - Configure different markdown flavors for specific file patterns using glob patterns
  - Example: `"docs/**/*.md" = "gfm"` in `[global.file-flavors]` section
  - Supports all flavor values: `commonmark`, `gfm`, `mkdocs`, `obsidian`, `mdbook`
  - File patterns are matched against relative paths from project root

### Fixed

- **MD028: Skip GFM alerts when checking blank lines in blockquotes** (fixes #126)
  - GFM alerts (`> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]`, `> [!CAUTION]`) require blank line separation to render correctly
  - MD028 now detects GFM alerts and allows blank lines between them
  - Case-insensitive detection supports both `[!NOTE]` and `[!note]`
  - Regular blockquotes between GFM alerts are still flagged correctly

- **MD032: Auto-fix handles varying blockquote whitespace** (fixes #268)
  - Auto-fix no longer breaks blockquote structure when lines have different spacing
  - Properly handles mixed `>` and `> ` prefixes within the same blockquote

- **MD032: Detect blockquotes before skip conditions** (fixes #284, #285)
  - Blockquote detection now runs first, preventing false positives inside blockquotes
  - Fixes cases where multi-paragraph list items in blockquotes triggered warnings

## [0.0.213](https://github.com/rvben/rumdl/compare/v0.0.212...v0.0.213) - 2026-01-08

### Fixed

- **MD031/MD046: Detect code blocks inside lists** (fixes #276)
  - MD031 with `list-items=true` now correctly flags fenced code blocks inside lists
  - MD046 with `style=fenced` now correctly flags indented code blocks inside lists
  - Uses pulldown-cmark for accurate CommonMark-compliant code block detection
  - Properly distinguishes between code blocks and footnote/admonition/tab content

- **MD057: Check reference-style link definitions for broken links** (fixes #274)
  - Reference-style link definitions like `[ref]: ./path.md` are now checked
  - Previously only inline links `[text](./path.md)` were validated
  - All existing validations apply: external URLs skipped, .html→.md fallback, URL decoding

- **MD007: "Do What I Mean" behavior for indent configuration** (fixes #273)
  - When `indent` is explicitly set without `style`, automatically use fixed style
  - Setting `indent = 4` now actually uses 4-space increments as expected
  - Warning shown if both `indent` and `style = "text-aligned"` are set (contradictory)

- **MD030: Prevent false positives in math blocks** (fixes #275)
  - Math blocks (`$$...$$`) are now detected and excluded from list marker spacing checks
  - Fixes incorrect warnings about list spacing inside LaTeX display math

## [0.0.212](https://github.com/rvben/rumdl/compare/v0.0.211...v0.0.212) - 2026-01-07

### Added

- **CLI: Show relative file paths in output by default** (fixes #266)
  - Add `--show-full-path` flag to opt into absolute paths
  - All output formats (text, JSON, SARIF, GitHub, GitLab, JUnit) now consistently use paths relative to project root or CWD

### Fixed

- **LSP: Respect FormattingOptions in formatting handler** (fixes #265)
  - `insertFinalNewline`: Add trailing newline if missing
  - `trimFinalNewlines`: Remove extra trailing newlines at EOF
  - `trimTrailingWhitespace`: Remove trailing whitespace from all lines
  - Applies FormattingOptions after lint fixes to match editor preferences

- **Fix coordinator: Re-check all rules after each fix for idempotency** (fixes #271)
  - `rumdl check --fix` now produces idempotent results
  - After each fix, all rules are re-checked with fresh LintContext
  - Handles cascading fixes (e.g., MD046 → MD040) in a single run

- **MD046: Preserve code indentation and skip MkDocs admonitions** (fixes #269, #270)
  - Converting fenced to indented code blocks now preserves internal indentation
  - MkDocs admonitions (`!!! note`, `??? warning`, `???+ tip`) are properly skipped

- **MD012: Fix EOF blank line removal in LSP formatting** (fixes #264)
  - Warning's fix replacement now correctly removes blank lines at EOF

- **MD072: Improved frontmatter key sorting** (fixes #265)
  - Use line-based reordering to preserve original YAML formatting
  - Fixed config warning about "unknown option: enabled"
  - Compute fix in check() to enable LSP formatting

## [0.0.211](https://github.com/rvben/rumdl/compare/v0.0.210...v0.0.211) - 2026-01-06

### Fixed

- **MD032: Handle blockquote continuation lines correctly** (fixes #260)
  - Blockquote continuation lines within the same blockquote level no longer incorrectly trigger "list should be surrounded by blank lines" warnings
  - Changed detection from checking if line starts with `>` to comparing blockquote nesting levels
  - Lists inside blockquotes like `> - item\n>   continuation` now lint correctly

- **MD071: Preserve trailing newlines when fixing frontmatter spacing** (fixes #262)
  - Auto-fix no longer removes the file's trailing newline
  - Prevents MD047 (files should end with newline) from triggering after MD071 fix

### Changed

- **Rules: Add aliases for MD070, MD071, MD072**
  - MD070: `nested-code-fence-collision`
  - MD071: `blank-line-after-frontmatter`
  - MD072: `frontmatter-key-sort`

## [0.0.210](https://github.com/rvben/rumdl/compare/v0.0.209...v0.0.210) - 2026-01-05

### Added

- **MD071: Blank line after frontmatter** (new rule)
  - Enforces a blank line between frontmatter closing delimiter and document content
  - Supports YAML (`---`) and TOML (`+++`) frontmatter formats
  - Auto-fixable

- **MD072: Frontmatter key sort** (new rule, disabled by default)
  - Checks that frontmatter keys are sorted alphabetically
  - Supports YAML and TOML frontmatter
  - Configurable `ignore` list for keys to exclude from sorting
  - Enable with `MD072.enabled = true` in configuration
  - Auto-fixable

### Fixed

- **MD022: Support kramdown Inline Attribute Lists** (fixes #259)
  - IAL syntax like `{: .class #id}` immediately after headings no longer triggers blank line warnings
  - IAL lines are treated as part of the heading element
  - Multiple consecutive IAL lines supported
  - Fix function preserves IAL attachment to headings

- **MD046: Use pulldown-cmark for code block detection**
  - More reliable code block detection using CommonMark-compliant parser
  - Fixes edge cases with nested and consecutive code blocks

- **MD072: Fix JSON depth tracking and regex initialization**
  - Use LazyLock for regex to avoid recompilation
  - Fix JSON nested object depth tracking when extracting keys

- **MD072: Stop at TOML table headers when extracting keys**
  - TOML table headers like `[section]` now properly terminate key extraction

## [0.0.209](https://github.com/rvben/rumdl/compare/v0.0.208...v0.0.209) - 2026-01-05

### Added

- **MD070: Nested code fence collision detection** (new rule)
  - Detects when inner code fences would prematurely close outer fences
  - Example: outer ` ``` ` containing inner ` ``` ` causes collision
  - Suggests using longer fences (` ```` `) for outer blocks
  - Configurable `languages` option to limit checking to specific info strings (default: `["", "markdown", "md"]`)
  - Auto-fix increases fence length to prevent collisions

### Fixed

- **MD040: Fix false positives on list-indented code blocks** (fixes #257)
  - Refactored to use pulldown-cmark for CommonMark-compliant code block detection
  - List-indented closing fences no longer incorrectly flagged as missing language
  - Eliminates manual fence state tracking that failed for consecutive code blocks

- **CLI: Support `respect-gitignore` in config files** (fixes #258)
  - Added `respect-gitignore` option to `[global]` section in `.rumdl.toml` and `pyproject.toml`
  - CLI flag `--respect-gitignore=false` syntax now works (previously only `--no-respect-gitignore`)

- **Release: Fix pre-built aarch64-linux binaries for 16K page systems** (fixes #256)
  - Pre-built binaries for `aarch64-unknown-linux-gnu` and `aarch64-unknown-linux-musl` now work on Asahi Linux and Raspberry Pi 5
  - Set `JEMALLOC_SYS_WITH_LG_PAGE=16` to configure jemalloc for 64K page compatibility
  - Previously crashed with "Unsupported system page size" on systems with 16K or 64K pages

- **List detection: Filter out YAML/TOML lists in frontmatter**
  - Frontmatter arrays like `tags: [foo, bar]` no longer incorrectly detected as markdown lists
  - Fixes false positives in MD004, MD005, MD007, MD030, and other list-related rules

- **List detection: Handle nested list items and tab indentation**
  - Nested items where content begins on the next line are now correctly parsed
  - Tab-indented nested lists now properly detected and validated

- **MD030: Eliminate false positives on hard-wrapped citations and continuations** (fixes #253)
  - Replaced manual regex-based list detection with pulldown-cmark parser for context-aware list item detection
  - Hard-wrapped citation continuations like `(Doe 2003, p.\n  1234)` no longer trigger false positives
  - Resolves LSP formatting infinite loop (adding trailing space → MD009 → removing space → MD030)
  - Added 16 comprehensive edge case tests covering citations, blockquoted lists, URLs, ISBNs, and mathematical expressions

- **Heading detection: Prevent list items from being detected as setext headings** (fixes #254)
  - Per CommonMark spec 4.3, setext heading content cannot be a list item, ATX heading, blockquote, thematic break, code fence, or HTML block
  - Incomplete list items (e.g., `- Orange` followed by `-`) no longer incorrectly detected as level 2 headings
  - Eliminates false positives in all heading-related rules (MD041, MD022, MD023, MD024, MD025, MD026, MD003, MD043)
  - Added comprehensive validation for all CommonMark setext heading exclusions

- **Output formatters: Correct severity field in JSON, JSON Lines, and Azure Pipelines formats**
  - Fixed bug where severity was always output as "error" regardless of actual severity level
  - JSON/JSON Lines/Azure formatters now correctly output "error", "warning", or "info" based on actual severity

## [0.0.208](https://github.com/rvben/rumdl/compare/v0.0.207...v0.0.208) - 2026-01-02

### Changed

- **Reflow: Replace manual emphasis parsing with pulldown-cmark**
  - Use pulldown-cmark for CommonMark-compliant emphasis, bold, and strikethrough detection
  - Removes ~100 lines of complex manual regex-based emphasis detection
  - Adds GFM strikethrough (`~~text~~`) support to sentence boundary detection

### Fixed

- **Reflow: Continue emphasis markers across sentence splits** (fixes #251)
  - When splitting emphasized text at sentence boundaries, each line now properly retains its emphasis markers
  - Example: `*Sentence one. Sentence two.*` now correctly splits to `*Sentence one.*` and `*Sentence two.*`

- **Reflow: Fix line_length=0 to mean "no wrapping"**
  - Previously `line_length=0` would wrap after every word due to condition always being true
  - Now correctly treats 0 as "unlimited line length" (no wrapping)

- **MD007: Resolve false positives on nested unordered lists in ordered lists** (fixes #247)
  - Nested unordered lists inside ordered lists now calculate expected indent based on parent's content column
  - Fixes ping-pong bug where MD007 fix would then trigger MD005, destroying nesting structure

- **MD009: Correct byte offset calculation for multi-byte characters**
  - Column positions now correctly account for UTF-8 multi-byte characters
  - Fixes incorrect warning positions when lines contain non-ASCII characters

- **MD027: Continue HTML block detection until blank line after closing tag**
  - CommonMark type 6 HTML blocks (like `<table>`) now correctly extend until the first blank line
  - Prevents false positives for blockquote indentation inside HTML tables

- **MD034: Resolve false positives for URLs in angle brackets and parentheses**
  - URLs inside angle brackets (`<https://example.com>`) no longer trigger bare URL warnings
  - URLs inside parentheses with descriptions are properly handled

- **MD037: Mask inline math spans before emphasis detection**
  - Asterisks inside inline math (`$p * q$`) no longer interfere with emphasis detection
  - Fixes false negatives where valid `* spaced emphasis *` was not detected

- **MD051: URL-decode CJK fragments before anchor matching**
  - Japanese, Korean, and Chinese heading fragments are now properly matched
  - URL-encoded fragments (e.g., `#%E6%97%A5%E6%9C%AC%E8%AA%9E`) correctly resolve to decoded anchors

- **MD057: Resolve false positives for email addresses and file references**
  - Email-style patterns and file references with @ symbols no longer trigger GitHub username warnings

- **MD069: Resolve false positives for nested strikethrough**
  - Properly handles strikethrough markers that appear in nested contexts

- **Config: Handle relative paths in find_project_root_from**
  - Configuration discovery now works correctly with relative file paths

- **Reflow: Preserve Hugo shortcodes as atomic elements**
  - Hugo shortcodes (`{{< >}}` and `{{% %}}`) are no longer broken across lines during text reflow

## [0.0.207](https://github.com/rvben/rumdl/compare/v0.0.206...v0.0.207) - 2025-12-30

### Added

- **CLI: Add `--flavor` option to override markdown flavor**
  - New CLI flag allows overriding the markdown flavor for a single run
  - Options: `commonmark`, `gfm` (GitHub Flavored Markdown)
  - Useful for testing files against different markdown specifications

### Fixed

- **MD029: Respect CommonMark list start values and preserve user intent** (fixes #247)
  - Ordered lists starting at values other than 1 (e.g., `11.`, `12.`, `13.`) are now validated correctly
  - Auto-fix no longer destroys user intent by changing `11.` to `1.` in properly numbered lists
  - Lists with `start` attribute > 1 will warn but not auto-fix, preserving semantic numbering

- **WASM: Convert byte-based columns to character offsets for JavaScript**
  - Column positions in WASM output now use character offsets instead of byte offsets
  - Fixes incorrect highlighting in editors when files contain multi-byte UTF-8 characters

### Changed

- **Docs: Add mise as an installation option**
  - README now includes mise (formerly rtx) as an alternative installation method

## [0.0.206](https://github.com/rvben/rumdl/compare/v0.0.205...v0.0.206) - 2025-12-28

### Fixed

- **MD013: Apply inline config before should_skip optimization** (fixes #241)
  - Inline configuration (e.g., `<!-- markdownlint-configure-file {"MD013": {"tables": false}} -->`) was not being applied when files had short lines
  - The should_skip optimization now uses effective config after parsing inline overrides

- **CLI: Warn about unknown rules in --enable/--disable flags** (fixes #243)
  - Using non-existent rule names now produces a warning instead of silently ignoring them
  - Invalid rules in all config entry points (CLI flags, config files) are now validated

- **MD034: Fix panic with multi-byte URLs and unbalanced parentheses**
  - URLs containing non-ASCII characters (e.g., Chinese Wikipedia URLs) followed by unbalanced parentheses no longer cause a panic
  - Fixed by using byte indices instead of character indices for string slicing

## [0.0.205](https://github.com/rvben/rumdl/compare/v0.0.204...v0.0.205) - 2025-12-27

### Fixed

- **MD037: Skip multi-line inline code spans**
  - Asterisks inside code spans that cross line boundaries no longer trigger false positives
  - Uses pulldown-cmark for accurate multi-line code span detection

- **MD031: Don't require blank line after frontmatter**
  - Code blocks and admonitions immediately after YAML/TOML frontmatter no longer trigger warnings
  - Matches markdownlint behavior for frontmatter handling

- **MD034: Handle URLs with parentheses in path** (fixes #240)
  - URLs like `https://example.com/page_(1)` no longer incorrectly flag the closing parenthesis
  - Centralized URL pattern handling for consistent behavior

- **MD046: Detect mixed whitespace indented code blocks**
  - Indented code blocks using tabs or mixed whitespace are now properly detected
  - 4-space indented fences correctly identified as indented code blocks

- **Heading fixes: Preserve original whitespace**
  - Auto-fix for heading rules now preserves the original spacing around heading text

- **CLI: Support rule aliases in --enable/--disable flags**
  - Rule aliases (e.g., `blanks-around-fences` for MD031) now work with CLI flags

### Changed

- **Regex patterns: Centralize URL detection**
  - Consolidated URL patterns with documentation for maintainability
  - Removed unused URL_REGEX and BARE_URL_REGEX

- **Tab expansion: Consolidate into shared utility**
  - CommonMark-compliant tab expansion now uses shared `visual_indent` utility
  - Consistent indentation detection across all rules

## [0.0.204](https://github.com/rvben/rumdl/compare/v0.0.203...v0.0.204) - 2025-12-26

### Fixed

- **MD007: Use per-parent indent logic instead of document-wide style**
  - Fixed incorrect warnings when nested lists had different indentation styles
  - Each parent list item now independently tracks its children's indentation

- **MD022: Distinguish horizontal rules from frontmatter delimiters**
  - HR patterns (`---`, `***`, `___`) after headings no longer incorrectly trigger blank line warnings
  - Centralized HR detection in `LineInfo` for consistent behavior across rules

- **LSP: Unify cross-file link extraction with MD057**
  - LSP diagnostics now report correct column positions for MD057 warnings
  - Created shared `extract_cross_file_links` utility used by both CLI and LSP
  - Ensures consistent position tracking between editor and command-line

## [0.0.203](https://github.com/rvben/rumdl/compare/v0.0.202...v0.0.203) - 2025-12-25

### Added

- **Config: Implement Ruff-style config inheritance model**
  - User config (`~/.config/rumdl/`) now serves as base, project config extends it
  - Project-level `enable`/`disable` are additive to user config by default
  - Clear precedence: CLI flags > project config > user config > defaults

- **MD001: Recognize frontmatter `title` as implicit H1**
  - Documents with `title:` in YAML frontmatter no longer require an H1 heading
  - Aligns with common static site generator behavior (Jekyll, Hugo, etc.)

### Fixed

- **MD057/MD051: Skip wikilinks in cross-file validation** (fixes #235)
  - Wikilinks (`[[page]]`) were incorrectly triggering "relative link does not exist" warnings
  - Wikilinks use a different linking system (Obsidian, etc.) and should not be validated as file paths

- **MD057: Fix LSP diagnostic position for cross-file links** (fixes #234)
  - LSP was pointing to link text `[...]` instead of URL `(...)`
  - Now correctly highlights the URL portion in editor diagnostics

- **MD012: Remove all trailing blank lines at EOF**
  - Previously only removed one trailing blank line per fix pass
  - Now removes all consecutive trailing blank lines in a single fix

- **Config: Add missing aliases for MD062/MD064/MD065 rules** (fixes #232)
  - Added kebab-case aliases for newer rules
  - Fixed MD069 typo in alias registration

- **CLI: Fail fast when `--config` conflicts with `--no-config`/`--isolated`**
  - These flags are contradictory and now produce a clear error instead of silently ignoring one

- **Cross-file validation: Fix duplicate warnings for same link**
  - MD051 and MD057 both contribute links to the workspace index with different column positions
  - Deduplication now ignores column differences, preventing duplicate warnings

## [0.0.202](https://github.com/rvben/rumdl/compare/v0.0.201...v0.0.202) - 2025-12-24

### Added

- **MD069 (no-duplicate-list-markers): Detect accidental duplicate list markers** (fixes #227)
  - Detects patterns like `- - text` that occur from copy-paste with editor auto-list-continuation
  - Supports all unordered markers: `-`, `*`, `+` and mixed combinations
  - Auto-fix removes the first marker: `- - text` → `- text`
  - Correctly ignores CLI flags (`- --verbose`), emphasis (`* *italic*`), and nested lists
  - Skips code blocks, frontmatter, and HTML comments

- **MD032 (blanks-around-lists): Add `allow-lazy-continuation` config option**
  - When enabled, allows list items to continue without blank lines in specific contexts
  - Useful for documentation styles that prefer compact list formatting

### Fixed

- **LSP: Make severity a first-class field on RuleConfig**
  - Severity configuration now properly propagates through LSP diagnostics
  - Fixes issue where custom severity settings were not reflected in editor diagnostics

### Changed

- **Documentation improvements**
  - Added `.ignore` file support documentation
  - Added LSP server documentation
  - Added footnote rules documentation and cache configuration
  - Added opt-in rules section to RULES.md

## [0.0.201](https://github.com/rvben/rumdl/compare/v0.0.200...v0.0.201) - 2025-12-24

### Added

- **CLI: Add `--fail-on` flag to control exit code by severity**
  - Configure minimum severity level that triggers non-zero exit code
  - Options: `error` (default), `warning`, `info`
  - `--fail-on warning` exits non-zero on warnings or errors
  - `--fail-on info` exits non-zero on any diagnostic
  - Useful for CI/CD pipelines with different strictness levels

- **Severity: Add Info severity level for low-priority issues**
  - New severity level below Warning for informational diagnostics
  - Allows rules to report suggestions without affecting exit codes by default
  - Can be promoted to affect exit codes via `--fail-on info`

- **MD060 (table-column-count): Smart max-width inheritance from MD013**
  - Automatically inherit `max-width` from MD013 `line-length` when not explicitly set
  - Reduces configuration duplication between MD013 and MD060
  - Explicit MD060 `max-width` still takes precedence

### Fixed

- **MD063 (heading-capitalization): Handle inline code at start of heading** (fixes #228)
  - Headings starting with inline code (e.g., `` `code` text ``) now correctly apply sentence case to subsequent text
  - Previously, the word after inline code was incorrectly lowercased
  - Applies to all non-text segments (code, links, HTML) at heading start

- **MD063 (heading-capitalization): Preserve acronyms and brand names in link text**
  - Link text with internal capitals (e.g., `[GitHub](url)`) is now preserved
  - `preserve_cased_words` setting applies to link text, not just plain text
  - Prevents incorrect lowercasing of brand names within links

- **MD063 (heading-capitalization): Handle inline HTML tags**
  - Inline HTML tags like `<kbd>`, `<abbr>`, `<code>` are now recognized as separate segments
  - Prevents HTML tags from interfering with capitalization detection
  - Supports self-closing tags and tags with attributes

- **MD063 (heading-capitalization): Preserve caret notation for control characters**
  - Caret notation like `^A`, `^C`, `^Z` (representing Ctrl+A, Ctrl+C, Ctrl+Z) is preserved
  - Prevents incorrect lowercasing of control character representations
  - Supports full range: `^@` through `^_` and `^A` through `^Z`

## [0.0.200](https://github.com/rvben/rumdl/compare/v0.0.199...v0.0.200) - 2025-12-23

### Added

- **CLI: Add `--no-defaults` flag to `rumdl config` command** (fixes #218)
  - Show only non-default configuration values, excluding defaults
  - Useful for seeing only customizations without the noise of default values
  - Works with both smart output (with provenance annotations) and `--output toml/json` formats
  - Mutually exclusive with `--defaults` flag
  - Displays helpful message when all configurations are using defaults
  - Supports filtering of global config, rule configs, and per-file-ignores

- **SARIF: Map severity field to SARIF result levels**
  - Error severity maps to SARIF "error" level
  - Warning severity maps to SARIF "warning" level
  - Improves integration with tools that consume SARIF output

- **Testing: Add O(n²) complexity regression testing infrastructure**
  - Detect potential quadratic time complexity issues in rules
  - Prevent performance regressions in line analysis algorithms

### Fixed

- **MD051 (link-fragments): Support extension-less cross-file links (GitHub-style)** (fixes extension-less link validation)
  - Recognize extension-less paths with fragments as cross-file links (e.g., `[link](page#section)` → `page.md#section`)
  - Resolve extension-less paths by trying markdown extensions (`.md`, `.markdown`, `.mdx`, etc.)
  - Handles GitHub-style links that omit file extensions, matching GitHub's rendering behavior
  - Applied to both link detection and cross-file validation
  - Reduces false positives in repositories using extension-less links

- **MD054 (link-image-style): Fix false positives for task lists and HTML tags** (fixes false positive detection)
  - Skip validation for links/images inside task list items (e.g., `- [ ] [link](url)`)
  - Skip validation for links/images inside HTML tags (e.g., `<a href="url">text</a>`)
  - Reduces false positives when links are part of task lists or HTML structures

- **MD057 (link-target-exists): Skip email addresses and fix absolute path bug** (fixes email and path handling)
  - Skip validation for email addresses (e.g., `mailto:user@example.com`)
  - Fix bug where absolute paths were incorrectly validated
  - Improves accuracy by correctly identifying email links vs file links

- **MD063 (heading-capitalization): Respect lowercase-words when inline code/link is last segment** (fixes #223)
  - When the last word in a heading is inline code or a link, respect `lowercase-words` configuration
  - Previously, inline code/link at the end was not checked against lowercase-words list
  - Ensures consistent capitalization rules apply to all heading segments

- **MD007 (ul-indent): Fix indent=1 edge case and integrate edge case tests** (fixes edge cases)
  - Fix handling of `indent = 1` configuration edge cases
  - Integrate comprehensive edge case tests for better coverage
  - Improves reliability for non-standard indent configurations

- **MD057 (link-target-exists): Point diagnostics to URL instead of link text** (fixes #226)
  - LSP diagnostics now point to the actual non-existent URL rather than the link text
  - Fixes incorrect positioning in editors where diagnostics appeared at wrong location
  - Makes diagnostics semantically correct by highlighting the actual problem
  - Improves both CLI and LSP diagnostic accuracy

- **File processor: Canonicalize file paths to prevent duplicate warnings**
  - Normalize file paths to resolve symbolic links and relative paths
  - Prevents duplicate warnings when the same file is referenced via different paths
  - Improves accuracy when processing files via symlinks or relative paths

### Performance

- **MD007 (ul-indent): Cache mixed list nesting detection and optimize blank line checks**
  - Cache results of mixed list nesting detection to avoid redundant calculations
  - Optimize blank line checks for better performance on large files
  - Reduces processing time for files with complex list structures

### Changed

- **Rules: Categorize severities by document impact**
  - Reorganized rule severities into meaningful categories
  - Structure-critical rules (MD001, MD002, MD003, etc.) remain Error
  - Style-preference rules (MD004, MD007, MD029, etc.) now Warning
  - Better alignment between severity and actual impact on document quality

- **Documentation: Add severity categorization section to RULES.md**
  - Documents the reasoning behind severity assignments
  - Explains the distinction between structural errors and style warnings
  - Helps users understand why rules have their assigned severity levels

- **Tests: Reorganize issue-specific tests into appropriate test files**
  - Moved Issue #210 tests to `tests/rules/md007_test.rs`
  - Moved Issue #209 tests to `tests/rules/md007_test.rs`
  - Moved Issue #197 tests to `tests/cli_integration_tests.rs`
  - Removed `issueXXX`-named test files per project conventions

## [0.0.199](https://github.com/rvben/rumdl/compare/v0.0.198...v0.0.199) - 2025-12-21

### Fixed

- **MD007 (ul-indent): Smart style auto-detection for custom indent values** (fixes #210)
  - When `indent` is set to a non-default value (e.g., `indent = 4`) without explicit `style`, MD007 now auto-detects the appropriate style
  - Pure unordered lists automatically use `fixed` style (markdownlint compatible)
  - Mixed ordered/unordered lists use `text-aligned` style to avoid oscillation with MD005
  - Previously, `indent = 4` was ignored when style wasn't explicitly set, causing incorrect validation
  - The auto-detection handles edge cases including multi-level mixed nesting, HTML comments, code blocks, frontmatter, and blank line list separation

- **MD063 (heading-capitalization): Fix preserve-cased-words for iOS and ignore-words for first word** (fixes #215, #216)
  - `preserve-cased-words` now correctly detects words starting with lowercase followed by uppercase (e.g., "iOS", "eBay")
  - `ignore-words` in sentence case now properly preserves words at the start of headings (e.g., "nvim" stays "nvim")
  - Previously, "iOS" was incorrectly converted to "ios" and "nvim config" became "Nvim config"

### Changed

- **Dependencies: Migrate from deprecated serde_yaml to serde_yml**
  - Replace unmaintained serde_yaml 0.9.34 with maintained fork serde_yml 0.0.12
  - Eliminates deprecation warnings during compilation
  - Compatible API with no behavior changes

## [0.0.198](https://github.com/rvben/rumdl/compare/v0.0.197...v0.0.198) - 2025-12-20

### Fixed

- **MD057 (link-target-exists): Support mdBook and doc site .html links**
  - Links to `.html` files now correctly resolve when corresponding `.md` source exists
  - Handles mdBook, Jekyll, Hugo and similar doc generators that compile `.md` to `.html`
  - Applied to both single-file `check()` and cross-file validation
  - Reduces false positives in documentation projects like rustc-dev-guide

## [0.0.197](https://github.com/rvben/rumdl/compare/v0.0.196...v0.0.197) - 2025-12-19

### Fixed

- **Config: Resolve per-file-ignores paths relative to project root** (fixes #208)
  - Previously, per-file-ignores patterns only matched with relative paths
  - Now works correctly in GitHub Actions where absolute paths are used
  - Patterns like `.github/file.md` now match `/home/runner/work/repo/.github/file.md`

- **MD007 (ul-indent): Remove auto-switch to fixed indentation style** (fixes #209)
  - Fixed oscillation between MD005/MD007 when formatting mixed ordered/unordered lists
  - Previously, setting `indent = 3` would auto-switch to fixed style, causing conflicts
  - Text-aligned style (default) now correctly handles mixed lists, matching markdownlint behavior
  - `rumdl fmt` now converges in a single pass for all list configurations

### Performance

- **Core: Reduce memory allocations and improve cache reliability**
  - Optimized internal data structures for better memory efficiency

## [0.0.196](https://github.com/rvben/rumdl/compare/v0.0.195...v0.0.196) - 2025-12-19

### Added

- **MD064 (no-multiple-consecutive-spaces): New rule to collapse multiple consecutive spaces** (thanks @mawkler in #202)
  - Flags multiple consecutive spaces (2+) in markdown prose
  - Provides auto-fix to collapse them to single space
  - Skips spaces in code, tables, HTML, front matter, and markdown syntax markers

- **MD065 (blanks-around-horizontal-rules): New rule to enforce blank lines around horizontal rules**
  - Ensures horizontal rules have blank lines before and after
  - Provides auto-fix to add missing blank lines
  - Skips Setext heading underlines

- **MD066 (valid-footnote-definition): New rule to validate footnote definitions**
  - Checks footnote definitions have proper syntax
  - Validates footnote labels are non-empty

- **MD067 (no-empty-footnote-ref): New rule to flag empty footnote references**
  - Detects footnote references with empty labels like `[^]`

- **MD068 (no-space-in-footnote-ref): New rule to flag spaces in footnote references**
  - Detects footnote references with spaces like `[^ note]`

### Fixed

- **WASM: Convert byte offsets to character offsets for JavaScript**
  - Fixes crashes in Obsidian plugin when applying fixes to content with multi-byte UTF-8 characters (Norwegian letters, emoji, etc.)

- **MD027 (no-multiple-space-blockquote): Skip list continuation indentation**
  - No longer reports false positives for properly indented list continuations in blockquotes

- **MD032 (blanks-around-lists): Detect thematic breaks as list terminators**
  - Thematic breaks (horizontal rules) now correctly terminate lists

- **MD036 (no-emphasis-as-heading): Skip emphasis inside HTML comments**
  - No longer reports false positives for emphasis markers in HTML comments

- **MD041 (first-line-heading): Skip badge images before headings**
  - Badge images at the start of a file no longer prevent heading detection

- **MD046 (code-block-style): Skip code blocks inside HTML comments**
  - No longer reports false positives for code blocks in HTML comments

- **MD051 (link-fragments): Recognize HTML and attribute anchors**
  - Cross-file fragment validation now recognizes anchors from HTML id attributes

- **MD057 (relative-links): Check for markdown source when .html link doesn't exist**
  - Links to `.html` files now check for corresponding `.md` source files

## [0.0.195](https://github.com/rvben/rumdl/compare/v0.0.194...v0.0.195) - 2025-12-17

### Added

- **MD063 (heading-capitalization): New rule for heading capitalization style**
  - Enforces consistent capitalization in headings (Title Case, Sentence case, or lowercase)
  - Preserves all-caps acronyms (e.g., "API", "HTTP", "AWS") in title case mode
  - Configurable via `MD063.style` option

### Fixed

- **MD012 (no-multiple-blanks): Detect blank lines across skipped regions**
  - Fixed detection of consecutive blank lines when frontmatter or code blocks are between them

- **MD013 (line-length): Check individual line lengths in reflow default mode**
  - Each line is now checked separately when reflow-mode is enabled

- **MD014 (commands-show-output): Improve message accuracy**
  - Better error messages and principled skip list for code blocks

- **MD018/MD023: Skip GitHub issue refs and hashtags in heading detection**
  - Lines like `#123` or `#hashtag` no longer falsely detected as ATX headings

- **MD033 (no-inline-html): Fix false positives**
  - Skip angle brackets inside link reference definition titles
  - Remove incorrect indentation-based code block skip

- **MD034 (no-bare-urls): Fix multiple edge cases**
  - Detect `www.example.com` as bare URL
  - Handle link reference definitions with titles
  - Resolve false positives in code spans

- **MD037 (no-space-in-emphasis): Skip template shortcode syntax**
  - Template syntax like `{* ... *}` no longer triggers false positives

- **MD042 (no-empty-links): Only flag empty URLs**
  - Links with text but empty URL are flagged; empty text is no longer an error

- **MD049 (emphasis-style): Report both opening and closing markers**
  - Warnings now point to both `*` or `_` markers in emphasis pairs

- **MD056 (table-column-count): Escape pipes in inline code**
  - Pipes inside inline code in tables no longer cause column count errors

- **MD057 (relative-links): Multiple path handling improvements**
  - Handle URL-encoded filenames (e.g., `%20` for spaces)
  - Support framework aliases (e.g., `@/` for src directory)
  - Handle angle-bracket paths (e.g., `<path/to/file.md>`)
  - Skip validation of absolute URL paths
  - Strip query parameters from URLs before file existence check

- **MD063: Preserve all-caps acronyms in title case headings**
  - Words like "API", "HTTP", "URL" maintain uppercase in title case mode

- **CLI: Fix exit code and messaging**
  - Return exit code 0 when all violations are fixed
  - Show accurate message when all violations are fixed

- **Heading detection: Skip multiline link syntax**
  - Lines inside multiline link definitions no longer falsely detected as headings

- **Internal: Add is_valid field and iterator for CommonMark headings**
  - Improved heading validation for rules that depend on heading structure

### Changed

- **MD059: Update alias to 'descriptive-link-text'** (thanks @martimlobao in #201)
  - Rule can now be referenced as `descriptive-link-text` in configurations

### Documentation

- **MD050: Document intentional deviation from markdownlint**
  - Clarified differences in emphasis style checking behavior

## [0.0.194](https://github.com/rvben/rumdl/compare/v0.0.193...v0.0.194) - 2025-12-12

### Added

- **LSP: workspace/didChangeConfiguration support**
  - LSP server now responds to configuration change notifications
  - Improved robustness and error handling in language server

- **Config: Typestate pattern for configuration validation**
  - Compile-time guarantees for configuration correctness
  - Invalid configurations are caught earlier in the pipeline

- **CI: GitHub Marketplace branding for GitHub Action**
  - Action now has proper branding for Marketplace visibility

### Fixed

- **MD057 (relative-links): Handle template variables and extensionless links**
  - Template syntax (Handlebars, Mustache, Jinja2) like `{{URL}}` now recognized and skipped
  - Extensionless links like `[Page](page)` now resolve to `page.md`
  - All URI schemes (file://, smb://, macappstores://, etc.) properly excluded (fixes #192)

- **Config: Remove misleading GFM/CommonMark warnings (fixes #195)**
  - `gfm` and `commonmark` flavors now silently work as expected
  - Parser already supports GFM extensions (tables, task lists, strikethrough)

- **Config: Discover markdownlint config via upward directory traversal**
  - `.markdownlint.yaml` and similar files now found in parent directories
  - Matches behavior of other linting tools

- **MD007 (ul-indent): Handle tab characters after blockquote markers**
  - Tab indentation after `>` marker now calculated correctly
  - Fixes false positives for lists in blockquotes with tabs

- **MD012 (no-multiple-blanks): Skip blank lines inside indented code blocks**
  - Blank lines within indented code blocks no longer trigger warnings

- **MD030 (list-marker-space): Analyze blockquoted list content correctly**
  - Lists inside blockquotes now properly analyzed instead of skipped

- **MD053 (link-image-reference-definitions): Recognize colons in reference labels**
  - Reference definitions with colons in the label (e.g., `[foo:bar]:`) now detected

- **lint_context: Check entire line for HTML comment marking**
  - Lines with inline comments (`<!-- comment --> content`) now handled correctly
  - Content after `-->` on the same line is properly processed

- **lint_context: Add missing HTML5 block elements**
  - Added: audio, video, source, track, canvas, svg, iframe, embed, object, menu, summary, noscript, search, template

- **lint_context: Handle nested blockquotes and JS comments in ESM blocks**
  - Improved parsing for complex nested structures

- **table_utils: Exclude list items from table row detection**
  - List items containing pipes no longer confused with table rows

- **lib: Handle mutex poisoning gracefully instead of panicking**
  - Recovers from poisoned mutexes for better stability

### Changed

- **Internal: Replace `Mutex<Option<Arc<T>>>` with `OnceLock`**
  - Cleaner initialization pattern for shared state

- **Internal: Replace tuple return with `FixResult` struct**
  - More descriptive return type for fix operations

### Documentation

- **README: Clarify markdownlint config upward traversal behavior**

## [0.0.193](https://github.com/rvben/rumdl/compare/v0.0.192...v0.0.193) - 2025-12-10

### Fixed

- **MD032 (blanks-around-lists): Complete fix for false positives (fixes #188, #190)**
  - Pipes in code spans (e.g., `` `foo || bar` ``) no longer trigger false table detection
  - Lazy continuation lines at indent=0 handled per CommonMark spec
  - Removed ad-hoc URL/link exclusion hacks in favor of proper `is_table_line()` detection
  - Fixed regression in v0.0.192 that affected list boundary detection

- **MD057 (relative-links): Resolve links per-file instead of caching base path**
  - Relative link resolution now correctly uses each file's directory
  - Prevents cross-file path resolution errors in multi-file projects

### Changed

- **Internal: Replace naive `contains('|')` checks with `is_table_line()`**
  - Structural separator detection now properly validates table structure
  - Requires pipes at start/end with ≥2 total, or separator line pattern

## [0.0.192](https://github.com/rvben/rumdl/compare/v0.0.191...v0.0.192) - 2025-12-10

### Added

- **Config: `cache` option to disable caching via config file (closes #153)**
  - Add `cache = false` to `[global]` section to persistently disable caching
  - Eliminates need to pass `--no-cache` flag on every invocation
  - Works in both `.rumdl.toml` and `pyproject.toml`

- **MD052 (reference-links-images): User-configurable `ignore` option**
  - Add patterns to skip specific reference links from validation
  - Useful for links handled by external tools or preprocessors

- **CI: Major version tag (`v0`) for GitHub Action**
  - Users can now reference the action as `rvben/rumdl@v0` for automatic minor updates

### Fixed

- **Inline config: Cross-file rules now respect disable comments (fixes #189)**
  - MD051 and MD057 now honor `<!-- rumdl-disable -->` and `<!-- rumdl-disable-next-line -->` comments
  - Previously these rules ran in a separate phase that bypassed inline config filtering

- **Config: Directory exclude patterns now match files within (fixes #186)**
  - Patterns like `docs/` now correctly exclude all files in that directory
  - Glob patterns are automatically expanded to match contained files

- **MD032 (blanks-around-lists): No longer triggers on pipes in inline code (fixes #188)**
  - Tables inside inline code blocks no longer confuse list boundary detection

- **MD005/MD037/MD041: Resolve false positives**
  - MD041: Setext headers with colons no longer cause issues
  - MD037: List items containing asterisks handled correctly
  - MD005: Sublist parsing improved for complex nested structures

- **Text reflow: Use proper table detection**
  - Replaced simplistic pipe check with robust table structure detection
  - Prevents incorrect reflow of table content

### Changed

- **Internal: Replace `RUMDL_FILE_PATH` env var with `source_file` field**
  - Cleaner API for accessing the current file path in rule implementations
  - No user-facing changes

## [0.0.191](https://github.com/rvben/rumdl/compare/v0.0.190...v0.0.191) - 2025-12-08

### Fixed

- **CLI: Handle broken pipe gracefully when piping to head (fixes #184)**
  - Output to closed pipes (e.g., `rumdl check . | head`) no longer causes error messages
  - SIGPIPE is now handled properly on Unix systems

- **Config: Resolve exclude patterns relative to config file location (fixes #185)**
  - Exclude patterns like `docs/*` now resolve relative to the project root (config file directory)
  - Previously patterns resolved relative to the current working directory, causing them to fail when running from a different directory with `--config`
  - This matches the behavior of Biome, Black, and markdownlint-cli2
  - **Note:** Users running from the project root (the common case) are unaffected

- **Docs: Correct build status badge to track release workflow**

## [0.0.190](https://github.com/rvben/rumdl/compare/v0.0.189...v0.0.190) - 2025-12-06

### Added

- **GitHub Action: New `rumdl-action` for CI integration**
  - Supports `version`, `path`, and `config` inputs
  - Enables easy integration of rumdl into GitHub workflows

- **CLI: Add `--rules` as alias for `--enable`**
  - More intuitive option name for specifying which rules to run
  - Example: `rumdl check --rules MD001,MD003 file.md`

### Fixed

- **LSP: Detect client diagnostic capabilities to avoid duplicate diagnostics (fixes #182)**
  - LSP server now checks if the client supports `textDocument/publishDiagnostics`
  - Prevents duplicate diagnostics when client pulls diagnostics instead of receiving pushes

- **MD005 (list-indent): Group sublists by parent content column**
  - Correctly handles ordered lists where marker widths vary (e.g., "1. " vs "10. ")
  - Sublists under parents with different content columns are now grouped separately
  - Prevents false positives when indent differences are caused by marker width variation

- **MD037/MD038: Handle multi-byte UTF-8 characters in emphasis detection**
  - Emphasis detection now correctly handles characters like CJK and emoji
  - Prevents false positives and incorrect column reporting for non-ASCII content

- **MD057 (existing-relative-links): Handle absolute paths as workspace-relative**
  - Absolute paths in markdown (e.g., `/CONTRIBUTING.md`) are now resolved relative to workspace root
  - Fixes false positives for links that reference files from the repository root

- **MD057 (existing-relative-links): Add filesystem fallback for case-sensitivity issues**
  - Improves link validation on case-insensitive filesystems
  - Reduces false positives on macOS and Windows

- **CLI: Canonicalize config path before changing working directory**
  - Config files specified with relative paths now work correctly
  - Fixes issue where config was not found after directory change

## [0.0.189](https://github.com/rvben/rumdl/compare/v0.0.188...v0.0.189) - 2025-12-05

### Fixed

- **MD061 (link-destination-exists): Default `case_sensitive` to `true` when loading from TOML**
  - Configuration parsing now correctly defaults to case-sensitive path checking
  - Aligns TOML config behavior with programmatic defaults

- **MD022 (blanks-around-headings): Treat HTML comments and frontmatter as transparent**
  - HTML comments between content and headings no longer trigger blank line warnings
  - Frontmatter is now invisible to blank line checking around headings

- **MD033 (no-inline-html): Skip code span content in multi-line span detection**
  - HTML tags inside multi-line code spans are no longer flagged
  - Prevents false positives for code examples containing HTML

- **MD032 (blanks-around-lists): Handle multi-line code spans in list detection**
  - Code spans spanning multiple lines no longer confuse list boundary detection
  - Fixes false positives for lists near complex code span usage

- **MD044 (proper-names): Skip HTML comments by default**
  - Proper name checking now excludes HTML comment content
  - Reduces noise from commented-out content

- **MD029 (ol-prefix): Use pulldown-cmark for list membership detection**
  - More accurate detection of which items belong to which ordered list
  - Handles edge cases with code blocks and other interrupting elements

### Changed

- **MD057 (table-pipe-style): Remove unused `skip_media_files` config option**
  - Simplifies configuration by removing non-functional option

## [0.0.188](https://github.com/rvben/rumdl/compare/v0.0.187...v0.0.188) - 2025-12-03

### Added

- **MD062 (link-destination-whitespace): New rule for detecting whitespace in link destinations**
  - Flags links with leading/trailing whitespace in destinations like `[text]( url )`
  - Supports auto-fix to trim the whitespace
  - Works in both CLI and LSP environments

- **Cross-file analysis infrastructure: Foundation for multi-file linting**
  - New `WorkspaceIndex` for indexing headings and anchors across files
  - Background index worker for LSP with debouncing and progress reporting
  - Reverse dependency tracking for efficient re-linting when files change
  - MD051 now validates cross-file link fragments against the workspace index

### Fixed

- **MD051 (link-fragments): Fix false positives for cross-file links without fragments**
  - Links like `[text](file.md)` no longer incorrectly flagged for empty fragments
  - Only validates fragments when explicitly provided (e.g., `[text](file.md#anchor)`)

## [0.0.187](https://github.com/rvben/rumdl/compare/v0.0.186...v0.0.187) - 2025-12-02

### Added

- **WASM: Implement Linter class API with configuration support**
  - New `Linter` class provides object-oriented API for WebAssembly builds
  - Supports configuration options for customizing lint behavior
  - Enables more flexible integration in JavaScript/TypeScript projects

### Fixed

- **MD053 (link-image-reference-definitions): Fix false positives for adjacent footnotes (fixes #177)**
  - Footnote references like `[^1][^2]` no longer trigger "unused reference" warnings
  - Uses pulldown-cmark for proper footnote parsing instead of regex

- **MD034 (no-bare-urls): Use pulldown-cmark for proper link parsing**
  - Bare URL detection now correctly identifies URLs already inside links
  - Prevents false positives for URLs that are properly formatted

- **MD010 (no-hard-tabs): Skip tabs in fenced code blocks**
  - Tabs inside fenced code blocks are no longer flagged
  - Preserves intentional tab characters in code examples

- **MD052 (reference-links-images): Disable shortcut reference checking by default**
  - Shortcut references like `[text]` without a following `[]` no longer trigger warnings
  - Reduces false positives in documents using shortcut reference style

- **MD025/MD023: Fix false positives after single-line code blocks (fixes #175)**
  - Comments like `# text` inside code blocks after single-line code blocks no longer flagged
  - Code block parsing now correctly handles edge cases

- **MD013/MD039: Fix reflow oscillation causing unstable output (fixes #170)**
  - Running `rumdl fmt` multiple times now produces stable output
  - Link formatting no longer conflicts with line length reflow

### Changed

- **Tests: Align test expectations with CommonMark spec and markdownlint reference**
  - Test suite updated to match authoritative behavior
  - Ensures compatibility with CommonMark specification

## [0.0.186](https://github.com/rvben/rumdl/compare/v0.0.185...v0.0.186) - 2025-12-01

### Added

- **WebAssembly support: Build and publish rumdl as npm package**
  - Use rumdl in browsers and Node.js via `@anthropic/rumdl` npm package
  - Includes `lint()` function for linting markdown content
  - Automated npm publishing via GitHub Actions

### Fixed

- **MD058 (blanks-around-tables): Fix duplicating table content during auto-fix**
  - Auto-fix no longer duplicates table content when adding blank lines
  - Correctly handles tables at various positions in the document

- **MD013 (line-length): Preserve nested linked images during text reflow**
  - Markdown images inside links like `[![alt](img.png)](url)` now preserved during line wrapping
  - Previously, the reflow logic could break such nested constructs

### Changed

- **Docs: Document rumdl-fmt pre-commit hook with version check**
  - Added documentation for the `rumdl-fmt` hook in pre-commit configuration
  - Includes version compatibility information

## [0.0.185](https://github.com/rvben/rumdl/compare/v0.0.184...v0.0.185) - 2025-11-28

### Added

- **Inline config: Support rule aliases in inline configuration comments**
  - Use human-readable aliases like `line-length` instead of `MD013` in inline comments
  - Example: `<!-- rumdl-disable line-length -->` now works alongside `<!-- rumdl-disable MD013 -->`
  - All rules now document their aliases in the rule documentation

### Fixed

- **MD061 (forbidden-terms): Register rule in mod.rs**
  - MD061 was added in v0.0.184 but was never registered, causing "Unknown rule" errors
  - The rule now works correctly for detecting forbidden terms like TODO, FIXME, etc.

## [0.0.184](https://github.com/rvben/rumdl/compare/v0.0.183...v0.0.184) - 2025-11-28

### Added

- **MD061 (forbidden-terms): New rule to flag forbidden terms in documents**
  - Configurable list of forbidden terms with case-sensitivity options
  - Useful for style guides, compliance, and consistency enforcement

### Fixed

- **Code blocks: Respect CommonMark fence indentation limit (0-3 spaces)**
  - CommonMark spec limits fenced code block indentation to 0-3 spaces relative to container
  - Document-level fences must have at most 3 spaces of indentation
  - Fences inside list items are correctly recognized (indentation is relative to list content)
  - Prevents false negatives when checking content inside deeply nested structures

- **LSP: Use whole-table fixes for table rules (MD055, MD056, MD058, MD060)**
  - Table rule fixes now replace the entire table instead of individual cells
  - Prevents fix corruption when multiple cells need adjustment
  - Improves reliability of auto-fix in IDEs

## [0.0.183](https://github.com/rvben/rumdl/compare/v0.0.182...v0.0.183) - 2025-11-27

### Fixed

- **MD056 (table-column-count): Respect MkDocs flavor for pipes in inline code (fixes #165)**
  - In MkDocs/Python-Markdown flavor, pipes inside backticks are NOT cell delimiters
  - Tables with inline code containing pipes (e.g., `` `x | y` ``) no longer trigger false positives
  - GFM flavor behavior unchanged (pipes in code ARE delimiters per spec)

- **MD060 (table-format): Respect MkDocs flavor for pipes in inline code**
  - Consistent with MD056 fix for MkDocs flavor support
  - Table formatting now correctly handles inline code with pipes in MkDocs mode

- **Schema: Use kebab-case for GlobalConfig properties**
  - JSON schema now uses kebab-case (e.g., `line-length`) matching config file conventions
  - Improves IDE auto-completion and validation for configuration files

### Changed

- **Refactor: Consolidate table row parsing into TableUtils**
  - Unified table parsing logic into shared utility module
  - Reduces code duplication between MD056 and MD060

- **Refactor: Decompose MD013 into module structure**
  - Split large `md013_line_length.rs` into separate files:
    - `mod.rs`: Main rule implementation
    - `helpers.rs`: Helper functions
    - `tests.rs`: Unit tests
  - Improves code organization and maintainability

## [0.0.182](https://github.com/rvben/rumdl/compare/v0.0.181...v0.0.182) - 2025-11-25

### Added

- **cache clean command**
  - Added `rumdl clean` command to clear the cache directory
  - Useful for forcing re-linting of all files

- **MD013 (line-length): Visual width mode for CJK and emoji**
  - Added `visual-width` option that counts CJK characters as double-width
  - Properly handles emoji and other wide characters for accurate line length checking
  - Useful for East Asian language documentation

- **MD013 (line-length): Custom abbreviation support**
  - Added `abbreviations` config option for defining custom abbreviations
  - Custom abbreviations are respected during sentence-per-line reflow
  - Prevents unwanted line breaks after user-defined abbreviations

- **Configuration file discovery: .config/rumdl.toml support**
  - Added support for `.config/rumdl.toml` as a valid configuration location
  - Follows XDG Base Directory-style pattern for project-level config
  - Discovery order: `.rumdl.toml` → `.config/rumdl.toml` → `pyproject.toml`

- **MD022 docs: Per-level configuration documentation**
  - Added documentation for per-level `lines-above` and `lines-below` arrays
  - Shows how to specify different spacing requirements for each heading level (h1-h6)

### Fixed

- **MD042 (no-empty-links): Wiki-style links no longer flagged as empty (fixes discussion #153)**
  - Wiki-style links like `[[Page Name]]`, `[[Folder/Page]]`, and `[[Page|Display Text]]` are now recognized
  - Prevents false positives for Obsidian/Notion-style wiki link syntax
  - Block references like `[[#^block-id]]` are also handled correctly

- **MD056 (table-column-count): Handle escaped pipes correctly in GFM tables (fixes #163)**
  - GFM table parsing now correctly handles backslash-escaped pipes (`\|`)
  - Inline code spans do NOT protect pipes from being cell delimiters (per GFM spec)
  - Only `\|` is treated as literal pipe content

- **MD060 (table-format): Accept tables that are already aligned (fixes #164)**
  - Tables with consistent column widths across all rows are now accepted as aligned
  - Short separator rows (e.g., `:--` instead of `:---`) no longer trigger reformatting
  - Reduces false positives for manually aligned tables

### Changed

- **Documentation: Corrected timestamps in CHANGELOG for versions 0.0.172-0.0.178**

## [0.0.181](https://github.com/rvben/rumdl/compare/v0.0.180...v0.0.181) - 2025-11-20

### Added

- **cache-dir configuration option**
  - Added support for `cache-dir` in `.rumdl.toml` and `pyproject.toml` config files
  - Precedence: CLI `--cache-dir` → `RUMDL_CACHE_DIR` env var → config file → default
  - Follows Ruff's configuration pattern for cache directory management
- **Termux installation support**
  - Added Termux User Repository install method to README (thanks @ha1ix in #157)

### Changed

- **BREAKING: Cache directory renamed from `.rumdl-cache` to `.rumdl_cache`**
  - Aligns with Ruff's naming convention (`.ruff_cache`)
  - Follows Rust ecosystem preference for underscores over hyphens
  - Migration: Old `.rumdl-cache` directories can be safely deleted

### Fixed

- **LSP: Exclude Unfixable rules from formatting and Fix All (fixes #158)**
  - Filter warnings from Unfixable rules (like MD033) before applying fixes during LSP formatting
  - Prevents unintended destructive changes (e.g., HTML deletion) during document formatting
  - Unfixable rules still available through Quick Fix actions for user choice
  - Fix All action now correctly excludes Unfixable rules
- **Cache directory now created at project root, not CWD (fixes #159)**
  - Cache directory is now anchored to the project root (determined by `.git` location)
  - Prevents multiple cache directories when running from subdirectories
  - Works consistently whether invoked from project root or any subdirectory
  - Behavior:
    - **With .git**: Cache at `.git` parent directory (true project root)
    - **Without .git**: Cache at config file location (fallback)
  - Follows Ruff's fix (PR #7962) for consistent cache placement

## [0.0.180](https://github.com/rvben/rumdl/compare/v0.0.179...v0.0.180) - 2025-11-19

### Added

- **MD022 (blanks-around-headings): Per-level unlimited blank handling**
  - Added per-level configuration to allow unlimited blank lines around specific heading levels
  - Enables fine-grained control over blank line requirements for different heading levels
  - Supports both global and per-level unlimited blank line settings

### Fixed

- **Range utilities: Handle UTF-8 character boundaries safely (fixes #154)**
  - Fixed panic when processing files with multi-byte UTF-8 characters (CJK, emoji)
  - String slicing operations now safely handle byte indices that fall in the middle of multi-byte characters
  - Added comprehensive test suite covering Korean, Chinese, Japanese characters, emoji, and edge cases
  - All string slicing operations now occur at valid UTF-8 character boundaries

- **MD041 (first-line-heading): HTML comments are now correctly skipped (fixes #155)**
  - HTML comments before headings are now treated as non-visible content and ignored
  - Aligns with documentation and markdownlint behavior
  - Multi-line HTML comments are properly handled using parser metadata
  - Fixed handling of deeply nested HTML headings

## [0.0.179](https://github.com/rvben/rumdl/compare/v0.0.178...v0.0.179) - 2025-11-18

### Fixed

- **MD041 (first-line-heading): Fixed multiline HTML detection for headings**
  - Replace manual HTML parsing with centralized `ctx.html_tags()` parser
  - Correctly handles nested HTML elements with multiline attributes
  - Fixes Issue #152: No longer incorrectly flags headings when preceded by multiline HTML

- **MD037 (no-space-in-emphasis): Improved warning message clarity**
  - Truncate long emphasis text in warning messages to prevent display issues
  - Long emphasis spans are now shown with ellipsis for better readability

### Performance

- **MD005 (list-indent): Eliminated O(n²) complexity by pre-computing parent relationships**
  - Pre-compute parent list item relationships during initial parsing
  - Reduces algorithmic complexity from O(n²) to O(n) for deeply nested lists
  - Improves performance for files with complex list structures

- **Optimized link/image regex patterns to prevent catastrophic backtracking**
  - Added atomic grouping and possessive quantifiers to regex patterns in `lint_context.rs`
  - Prevents regex engine from exponential backtracking on pathological inputs
  - Improves parsing speed for files with many links and images

### Changed

- **MD033 (no-inline-html): Refactored to use centralized HTML parser**
  - Removed 109 lines of broken `find_multiline_html_tags()` function that detected 0 multiline HTML tags
  - Replaced two-pass approach (single-line regex + multiline detection) with single-pass using `ctx.html_tags()`
  - Now correctly detects all multiline HTML tags (previously missed 100% of them)
  - Follows pattern from MD041 refactoring for consistency
  - Preserves all existing filters (code blocks, kramdown, comments, etc.)

### Added

- **Comprehensive MD005 test coverage**
  - Added 21 new edge case tests for list indentation detection
  - Updated unicode test to verify dynamic parent relationship detection
  - Ensures robustness for nested and complex list structures

## [0.0.178](https://github.com/rvben/rumdl/compare/v0.0.177...v0.0.178) - 2025-11-17

### Performance

- **Critical: Eliminated O(n²) bottleneck in list block parsing (Issue #148)**
  - Replaced nested loop with forward-scanning O(n) algorithm using state tracking
  - Performance improvement: 900-line files with nested lists now parse in ~20ms (previously 50+ seconds)
  - User-reported case: 890-line file improved from 50.2s to ~0.2s (250x speedup)
  - User-reported case: 1780-line file improved from 347s to ~0.4s (867x speedup)
  - Algorithm now scales linearly O(n) instead of quadratically O(n²)
  - Uses two tracking variables to detect list-breaking content and validate continuation indentation
  - Extracted `reset_tracking_state()` helper to eliminate code duplication
  - Replaced magic number 2 with `UNORDERED_LIST_MIN_CONTINUATION_INDENT` constant

### Changed

- **Code cleanup: Removed unused O(n²) trap methods**
  - Removed `links_on_line()` and `images_on_line()` methods from `LintContext`
  - These methods were never used but could cause performance issues if called in loops

### Added

- **Comprehensive regression tests for list block parsing**
  - 27 new tests covering edge cases: consecutive items, list-breaking content, indentation rules
  - Performance tests verify O(n) scaling for 1000+ item lists
  - Tests reproduce exact Issue #148 pattern (nested lists with brackets)

## [0.0.177](https://github.com/rvben/rumdl/compare/v0.0.176...v0.0.177) - 2025-11-17

### Fixed

- **MD003 (heading-style): Fixed non-deterministic test failure**
  - Eliminated flaky behavior caused by HashMap iteration order when multiple heading styles had equal counts
  - Added deterministic tiebreaker that prefers ATX style over Setext styles
  - Ensures consistent style detection across all test runs

- **MD044 (proper-names): Added international character support**
  - Added tilde characters (ã, õ) and Nordic å to ASCII normalization
  - Enables proper name matching for international cities like São Paulo, Coimbra, and Århus

- **MD013 (line-length): Fixed infinite hang in sentence-per-line reflow mode**
  - Fixed abbreviation detection causing hang on words ending in letter sequences
  - Corrected logic to properly detect abbreviations vs. sentence endings
  - Issue #150: Resolves infinite loop that occurred with certain text patterns

- **Table style detection improvements**
  - MD055/MD056/MD058: Now analyze all table rows to detect style, not just first row
  - Prevents false positives when first row has different separator style than rest of table

- **Code quality fixes**
  - Resolved Issues #151 and #152 with comprehensive test coverage
  - Eliminated code duplication in MD005, MD042, and other rules
  - Extracted shared helper methods to reduce maintenance burden

### Added

- **MD013: Comprehensive abbreviation detection tests**
  - 42 test cases covering sentence-per-line reflow edge cases
  - Validates correct behavior for abbreviations, acronyms, and punctuation patterns

- **Text reflow test organization**
  - Separated 42 integration tests into dedicated test file (`text_reflow_test.rs`)
  - Follows established codebase pattern for test organization
  - Improves maintainability while keeping 1 private helper test inline

### Changed

- **MD029 (ordered-list-prefix): Improved warning messages**
  - Messages now include contextual style information
  - Shows both configured style and detected document style for clarity
  - Examples: "configured style 'one'" vs "document style 'ordered'"

- **MD029 rule name standardization**
  - Removed deprecated MD029-style suffix variant
  - Unified to single consistent "MD029" identifier across codebase

### Performance

- **Memory optimization in MD005 and MD042**
  - Reduced memory allocations in list consistency and link reference checks
  - More efficient data structure usage

## [0.0.176](https://github.com/rvben/rumdl/compare/v0.0.175...v0.0.176) - 2025-11-14

### Added

- **Git-style intelligent configuration merging**
  - User and project configs can now intelligently combine instead of simply overriding
  - `disable` array uses union semantics - user can add to project disables
  - `enable` array uses replace semantics - project can enforce specific rules
  - When a rule appears in both `enable` and `disable`, `enable` wins (project can override user)
  - Configuration hierarchy is now explicit and follows Git's pattern:
    - Default (0) < UserConfig (1) < PyprojectToml (2) < ProjectConfig (3) < CLI (4)
  - Renamed config sources for clarity:
    - `ConfigSource::RumdlToml` → `UserConfig` (global user config)
    - `ConfigSource::RumdlToml` → `ProjectConfig` (project-level config files)
    - Removed `Markdownlint` source (now uses `ProjectConfig`)
  - New API methods:
    - `SourcedValue::merge_union()` - additive merging for disable arrays
    - `SourcedValue::merge_override()` - replacement merging for enable arrays
  - Example use cases:
    - User disables MD013 globally → Project enables MD013 → MD013 is enabled ✓
    - Project disables MD001, MD003 → User disables MD013 → All three are disabled ✓
  - 17 comprehensive tests covering merge semantics, precedence, and conflict resolution
  - Matches configuration pattern used by git, eslint, prettier, and other modern tools

### Performance

- **Major memory optimizations eliminating string allocations**
  - Converted `LineInfo` to use byte ranges instead of owned strings (50-80% memory reduction)
  - Eliminates N string allocations where N = number of lines in document
  - Added zero-copy `content(&self, source: &str) -> &str` method for on-demand access
  - Converted `LineIndex` to borrow `&'a str` instead of cloning (eliminates one full document copy per lint operation)
  - Converted `ParsedLink`/`ParsedImage` to use `Cow<'a, str>` (60-80% reduction in heap allocations for link/image parsing)
  - Zero-cost when borrowing, minimal overhead when owning - most data borrowed directly from source

- **Eliminated O(n²) complexity in multiple rules**
  - Fixed quadratic bottlenecks in MD027 (Multiple spaces after blockquote symbol)
  - Fixed quadratic bottlenecks in MD020 (No space inside hashes on closed atx style heading)
  - Fixed quadratic bottlenecks in MD046 (Code block style)
  - All three rules now use pre-computed context data with O(1) lookups

- **Optimized CLI commands**
  - `rumdl config` now executes in ~18ms (eliminated duplicate rule instantiation)
  - Removed duplicate instantiation of ~50 rule objects between main.rs and formatter.rs
  - Cleaner architecture with single source of truth for rule instances

### Fixed

- **Config loading: User config now always loaded as base layer (#131)**
  - Fixed LSP server ignoring user config when finding project-level config files
  - User configuration is now always loaded first (unless `--no-config` is used)
  - Project configs merge on top of user config, CLI flags have highest priority
  - Configuration hierarchy now consistent between CLI and LSP:
    1. User/global config (`~/.config/rumdl/rumdl.toml`) - base layer
    2. Project config (discovered or explicit) - overrides user config
    3. CLI flags - highest priority
  - Matches pattern used by git, eslint, prettier, and other tools
  - Added regression test verifying user config preserved with explicit project config

- **MD035: Frontmatter delimiter false positives (#40)**
  - Fixed incorrect flagging of YAML/TOML frontmatter delimiters (`---`/`+++`) as horizontal rules
  - Rule now correctly skips frontmatter in three places:
    - `most_prevalent_hr_style()` - don't count frontmatter HRs for prevalence
    - `check()` - don't flag frontmatter delimiters as violations
    - `fix()` - don't replace frontmatter delimiters when fixing
  - Uses pre-computed `LineInfo.in_front_matter` field for efficient detection

### Changed

- **Architecture: Consistent use of pre-computed context data**
  - MD035 now uses pre-computed `LineInfo.in_front_matter` instead of function calls
  - All rules now consistently use `ctx.line_index` for line-based operations
  - Eliminates redundant function calls and O(n) scans
  - More efficient with O(1) field access patterns

- **Test infrastructure improvements**
  - Implemented dynamic fixture downloading for performance tests
  - Test downloads now happen on-demand instead of being checked into repository
  - Better handling of large test files for performance benchmarking

- **Test quality improvements**
  - Corrected ESM block test assertions to match actual MDX behavior
  - ESM blocks only exist at TOP of MDX files and end at first non-ESM line
  - Tests now assert correct behavior rather than documenting implementation quirks
  - Fixed MD033 test assertions to properly validate HTML inline rules

### Breaking Changes

**For library users only** (CLI users unaffected):

- `LineInfo.content` field is no longer public - use new `content(source: &str)` method instead
- Since `LineInfo` was primarily internal API, impact should be minimal

## [0.0.175](https://github.com/rvben/rumdl/compare/v0.0.174...v0.0.175) - 2025-11-12

### Added

- **Universal wiki-link and Obsidian block reference support**
  - Added recognition of `[[wiki-links]]` across all rules
  - Added support for Obsidian block references `[[note#^block-id]]`
  - Prevents false positives in link/heading detection rules
  - Works with all extended markdown flavors that support wiki-links

- **Type-safe configuration wrappers**
  - Added `HeadingLevel` type with validation (1-6 range)
  - Added type-safe wrappers for MD007, MD009, MD010 configuration
  - Added type-safe configuration for MD013 and MD030
  - Added type-safe configuration for MD022, MD012, MD060
  - Compile-time validation prevents invalid configuration values
  - Backward compatible with snake_case field names via serde aliases

- **Memory profiling for non-Linux platforms**
  - Added cross-platform memory profiling support
  - Uses physical memory instead of virtual memory for benchmarking
  - Enables performance analysis on macOS and Windows

### Fixed

- **MD041: mdBook preprocessor directive false positives**
  - MD041 now skips files containing only mdBook preprocessor directives (e.g., `{{#include file.md}}`)
  - These composition/routing files are not standalone content and don't require headings
  - Eliminates false positives on mdBook include-only files
  - Supports all mdBook directives: `{{#include}}`, `{{#playground}}`, `{{#rustdoc_include}}`, etc.
  - Handles files with directives mixed with HTML comments
  - Added comprehensive test coverage for mdBook directive patterns

- **MD042: Inline code in link text false positives**
  - Fixed incorrect flagging of code spans within link text
  - MD042 now correctly handles patterns like `[code with \`backticks\`](url)`
  - Prevents false positives when links contain inline code
  - Added regression test covering this case

- **Config import: markdownlint option mapping (#137)**
  - `rumdl import` now correctly maps markdownlint-specific option names to rumdl equivalents
  - MD013: Maps `stern` → `strict`, warns about incompatible options (code_block_line_length, heading_line_length)
  - MD054: Warns about incompatible `style`/`styles` options (rumdl uses individual boolean flags)
  - Prevents "Unknown option" warnings when importing markdownlint configs
  - Added helpful warnings explaining config model differences

- **MD011: Footnote reference false positives (#147)**
  - Fixed incorrect flagging of valid markdown: `[link](url)[^footnote]`
  - MD011 now skips footnote references (starting with `^`)
  - Already had support for reference links, now extended to footnotes
  - Added regression test covering this case

- **MD013: Front matter line length (#146)**
  - MD013 now correctly skips YAML/TOML front matter blocks
  - Prevents false positives on long lines in document metadata
  - Works with both `---` (YAML) and `+++` (TOML) front matter delimiters
  - Added regression test covering this case

- **Config system: kebab-case support**
  - MD041: Converted to serde-based config with kebab-case support
  - Added backward compatibility aliases for snake_case field names
  - Now properly supports both `front-matter-title` and `front_matter_title`
  - Removed undocumented config options from MD032 and MD038

- **MD004: Simplified configuration**
  - Refactored to use derives instead of manual implementation
  - Cleaner code while maintaining full functionality

- **Test infrastructure improvements**
  - Migrated from deprecated `Command::cargo_bin` to `cargo_bin_cmd!` macro
  - Fixed Homebrew installation docs (removed unnecessary `brew tap`)

### Changed

- **Consistency checking: Prevalence-based style detection**
  - Converted MD003, MD004, MD046, MD048, MD049, MD050, MD055 from "first-found" to "prevalence-based" logic
  - Rules now count ALL occurrences and enforce the most commonly used style
  - Tie-breakers prefer industry standards (GitHub, CommonMark recommendations)
  - More accurate representation of document's actual style intent
  - Better user experience: rules adapt to what you mostly use, not just the first instance
  - Affected rules:
    - MD003 (heading-style): ATX vs Setext vs Closed ATX
    - MD004 (ul-style): dash, asterisk, plus, or consistent
    - MD046 (code-block-style): fenced vs indented
    - MD048 (code-fence-style): backticks vs tildes
    - MD049 (emphasis-style): asterisk vs underscore
    - MD050 (strong-style): asterisk vs underscore
    - MD055 (table-pipe-style): leading/trailing pipe consistency
  - Updated documentation to reflect prevalence-based behavior

- **Dependencies**
  - Upgraded schemars from 0.8 to 1.1
  - Updated all dependencies to latest compatible versions
  - Updated dependencies to latest patch versions

## [0.0.174](https://github.com/rvben/rumdl/compare/v0.0.173...v0.0.174) - 2025-11-10

### Fixed

- **MD046: False positives with multi-paragraph footnotes (#142)**
  - Fixed incorrect flagging of indented continuation paragraphs in footnote definitions
  - Added comprehensive footnote detection following CommonMark footnote extension spec
  - Implements proper block continuation context tracking for footnotes
  - Prevents confusion between actual indented code blocks and footnote continuations
  - Example that now works correctly:

    ```markdown
    [^1]: First paragraph of footnote.

        Second paragraph (indented, but not a code block).
    ```

  - Added 11 specification-based tests ensuring robust footnote handling

- **CLI: Differentiate `--quiet` and `--silent` flags (#141)**
  - `--quiet`: Shows diagnostics but suppresses progress/summary (matches Ruff behavior)
  - `--silent`: Suppresses all output including diagnostics (exit code still reflects violations)
  - Previously both flags behaved identically, hiding all output
  - Updated help text to clarify the distinction

- **LSP: Server now respects `--config` argument (#140)**
  - Added proper support for `--config` flag in `rumdl server` command
  - Config file path validation with clear error messages for missing files
  - Config path properly passed through entire LSP initialization stack
  - Enables custom configuration files for LSP/editor integrations

## [0.0.173](https://github.com/rvben/rumdl/compare/v0.0.172...v0.0.173) - 2025-11-08

### Added

- **MD060: Table format rule with Prettier-style auto-compact**
  - New rule enforcing consistent table column alignment (aligned/compact/tight styles)
  - **Auto-compact threshold**: Tables exceeding max-width automatically use compact formatting
  - Configurable via `max-width` setting (0 = inherit from MD013's line-length)
  - Generates informative warnings showing actual width vs threshold
  - Disabled by default (opt-in feature)
  - Handles edge cases: zero-width characters, escaped pipes, HTML comments
  - Respects column alignments (left/center/right) in aligned mode

- **MD043: Wildcard pattern support for heading structures**
  - New wildcard patterns for flexible heading structure validation
  - Allows `*` placeholders in heading text for dynamic content
  - Edge case handling for complex heading hierarchies

- **MD044: HTML elements configuration option**
  - New `html-elements` configuration to customize proper name handling
  - Allows project-specific proper name enforcement

- **RUMDL_CACHE_DIR environment variable**
  - Override default cache directory location via environment variable
  - Useful for CI/CD pipelines and custom cache management

### Fixed

- **Definition list support in reflow mode (#136)**
  - Definition lists (Extended Markdown syntax) are now correctly preserved during text reflow
  - Prevents incorrect joining of terms with definitions (e.g., `Term\n: Definition` no longer becomes `Term : Definition`)
  - Supports PHP Markdown Extra, Kramdown, Pandoc, Hugo, and other extended Markdown flavors
  - Works with all reflow modes including sentence-per-line

- **MD054: Error message alignment**
  - Corrected error messages to match implementation behavior
  - Documentation now accurately reflects link/image style validation

- **MD041: Front matter title config schema**
  - Added missing `front_matter_title` options to configuration schema
  - Fixes config validation errors when using front matter title feature

- **LSP: pyproject.toml validation**
  - LSP now verifies `[tool.rumdl]` section exists before using pyproject.toml
  - Prevents errors when pyproject.toml exists but doesn't contain rumdl config

- **CLI: Rule registration**
  - Fixed MD057, MD059, MD060 rules not being registered in CLI
  - All rules now properly available for use

### Changed

- **Documentation: TOML format migration**
  - Converted all configuration examples from YAML to TOML
  - Reflects modern configuration best practices
  - Improved clarity for MD013 reflow requirement in README

## [0.0.172](https://github.com/rvben/rumdl/compare/v0.0.171...v0.0.172) - 2025-11-06

### Added

- **MD059: Link text style rule achieving 100% markdownlint compatibility**
  - New rule for enforcing consistent link text formatting
  - Matches markdownlint column reporting behavior
  - Completes full parity with markdownlint rule set

- **pulldown-cmark BrokenLink callback integration**
  - Enhanced link reference validation using parser callback
  - Better detection of undefined reference-style links
  - Improved accuracy for MD052 and related rules

### Fixed

- **Critical: UTF-8 character boundary panic in ordered list detection**
  - Fixed crash when processing markdown with multi-byte UTF-8 characters (Japanese, Chinese, Korean, etc.)
  - Root cause: Character index was incorrectly used as byte index for string slicing
  - Now converts character positions to byte positions using `char_indices().nth()`
  - Discovered during validation on javascript-algorithms repository (193k ⭐)
  - Affected any non-English documentation with multi-byte UTF-8 near numbered lists

- **pulldown-cmark escaped bracket workaround**
  - Workaround for pulldown-cmark bug where `\[` and `\!` are incorrectly parsed as links/images
  - Violates CommonMark spec Example 14 for backslash escapes
  - Filters 90% of false positives with byte-level escape pattern detection
  - Correctly handles: `\[escaped\]`, `\![not an image](url)`
  - Known limitation: `\[text][ref]` reference-style links still produce 1 false positive
  - Bug report filed for upstream fix

- **MD042: False positives on autolinks**
  - Fixed empty link detection incorrectly flagging autolinks like `<https://example.com>`
  - Autolinks are now correctly excluded from empty link checks

- **MD033: HTML tags inside HTML comments**
  - Fixed false positives when HTML tags appear inside HTML comments
  - Centralized HTML comment detection for consistent behavior across rules
  - HTML comments now properly ignored: `<!-- <div>not flagged</div> -->`

- **MD051: GitHub ASCII normalization**
  - Implemented proper GitHub anchor generation with ASCII normalization
  - Handles edge cases like backtick-wrapped angle brackets: `` `<FILE>` `` → `#file`
  - Verified against actual GitHub.com rendering behavior

- **MD052: Complete Jinja template support**
  - Added Jinja template range checks to regex-based shortcut reference detection
  - Fixes false positives on `[reference]` patterns in Jinja templates
  - Completes Jinja support across all link-related rules (MD039, MD042, MD051, MD052)

- **MD039/MD042/MD051: Jinja template checks**
  - Added Jinja template range checks to prevent false positives
  - All rules using `ctx.links`/`ctx.images` now skip Jinja template markers
  - Validated on real-world Jinja templates (pyo3/.towncrier.template.md)

- **Link/image text extraction: Whitespace preservation**
  - Fixed loss of leading/trailing whitespace in link text and image alt text
  - pulldown-cmark strips newlines from Text events, causing whitespace loss
  - Now extracts directly from source bytes between brackets for perfect fidelity
  - Verified: `[\nNewline\n](url)` → text correctly preserved with newlines

### Changed

- **⚠️ BREAKING: Removed MD002 (first-heading-h1) and MD006 (ul-start-left) rules**
  - Removed for 100% markdownlint compatibility
  - markdownlint deprecated these rules in favor of more specific alternatives
  - **Migration**: Remove MD002 and MD006 from your `.rumdl.toml` config if present

- **Refactoring: Modernized codebase with Rust 1.91.0 features**
  - Migrated `once_cell::sync::Lazy` to `std::sync::LazyLock` (stable in Rust 1.80)
  - Improved error handling by replacing `unwrap()`/`expect()` with proper error propagation
  - Replaced defensive fallbacks with `unreachable!()` where appropriate
  - Eliminated unreachable panics and improved code robustness
  - Removed `_fix` boolean redundancy and cleaned up dead code

- **Refactoring: HTML comment detection centralized**
  - MD033 now uses centralized `html_utils::find_html_comments()` for consistency
  - Eliminates duplicate HTML comment parsing logic

### Performance

- **12-15% speed improvement from pulldown-cmark migration**
  - Migrated link/image parsing from regex-based approach to pulldown-cmark parser
  - Benchmark results: 12-15% faster on representative markdown files
  - More accurate CommonMark compliance
  - Better handling of edge cases and complex markdown structures

## [0.0.171](https://github.com/rvben/rumdl/compare/v0.0.170...v0.0.171) - 2025-11-03

### Added

- **MD060: Table column formatting with markdownlint compatibility**
  - Full table formatting rule with auto-fix capability
  - Four formatting styles: `aligned`, `compact`, `tight`, and `any` (default)
  - `any` style detects existing formatting and enforces consistency
  - Supports CJK characters and emoji
  - Handles alignment indicators (`:---`, `:---:`, `---:`)
  - Skips ZWJ emoji sequences to prevent corruption
  - Configuration: `MD060.enabled = false` (opt-in), `MD060.style = "any"`

### Fixed

- **MD053: CommonMark compliance for list continuations**
  - Fixed false positives when backtick references appear in list continuation paragraphs
  - Enhanced ordered list marker detection for multi-digit lists (10., 123.)
  - Implemented column-based indentation model per CommonMark spec
  - Distinguishes list continuation paragraphs from code-in-lists
  - Validated against 1,562 markdown files with 0 false positives

- **LSP: Global config fallback**
  - Fixed global config loading when no project-specific config exists
  - Now properly falls back to `~/.config/rumdl/.rumdl.toml`
  - Added test coverage for fallback behavior

- **LSP: Fixed test expectations for camelCase serialization**
  - LSP initialization options use camelCase per LSP specification
  - Corrected test assertions to match actual camelCase behavior

- **Fix mode: Type-safe exit code semantics**
  - Added `FixMode` enum for clear fix/check mode distinction
  - Improved code maintainability and type safety

### Changed

- **⚠️ BREAKING: MD013 `tables` default changed to `false`**
  - Previously defaulted to `true`, causing conflicts with table formatting rules
  - Now defaults to `false` for better user experience
  - **Migration**: If you rely on MD013 checking table line lengths, add to `.rumdl.toml`:

    ```toml
    [MD013]
    tables = true
    ```

  - This prevents false positives when using MD060 or other table formatting tools

## [0.0.170](https://github.com/rvben/rumdl/compare/v0.0.169...v0.0.170) - 2025-10-31

### Added

- **Include non-standard file extensions** (#127)
  - New `--include` CLI flag to check files with non-standard extensions
  - Example: `rumdl check --include "*.txt" --include "*.text"`
  - Useful for documentation files with custom extensions
  - Respects `.rumdl.toml` configuration: `include = ["*.txt", "*.text"]`

### Fixed

- **MD055: Preserve user formatting when fixing pipe placement** (#129)
  - Changed from full table reconstruction to surgical pipe addition/removal
  - User's intentional spacing and alignment are now preserved
  - Follows Unix philosophy: do one thing (fix pipes) well
  - Example: `| Cell 1   | Cell 2` → `| Cell 1   | Cell 2 |` (spacing preserved)

- **MD053: Allow backtick references with `::` and spaces** (#128)
  - Fixed false positives for Rust-style references like `` [`std::vec::Vec`] ``
  - Now correctly handles references containing `::` within backticks
  - Improves accuracy for Rust documentation and technical content

### Documentation

- **MD028: Clarified rule behavior for consecutive blockquotes** (#126)
  - Updated documentation to accurately reflect that MD028 flags consecutive blockquote *starts*
  - Not a bug - working as designed per markdownlint specification
  - Prevents confusion about expected behavior

### Changed

- **Rust toolchain updated to 1.91.0** (from 1.89.0)
  - Ensures compatibility with latest Rust features and improvements
  - Better performance and compilation times

## [0.0.169](https://github.com/rvben/rumdl/compare/v0.0.168...v0.0.169) - 2025-10-30

### Performance

**MASSIVE PERFORMANCE IMPROVEMENTS**: This release delivers 7-53x faster linting through systematic elimination of O(n²) bottlenecks and algorithmic optimizations. rumdl is now 16-29x faster than
markdownlint-cli2 on real-world repositories.

- **Fix catastrophic O(n²) bottleneck in FilteredLinesIter** ⭐ THE GAME CHANGER
  - Eliminated `content.lines().collect()` from inside Iterator::next() method
  - Single-file optimization delivered 7,600x speedup for affected rules
  - MD011: 6.00s → 0.785ms (7,644x faster)
  - MD012: 5.95s → 1.643ms (3,621x faster)
  - Impact: Stress test (10k lines): 9,987ms → 187ms (53x faster)
  - Impact: Rust Book (478 files): 2,646ms → 269ms (9.8x faster)
  - Impact: PyO3 (76 files): 2,004ms → 262ms (7.6x faster)

- **Pre-compute LintContext data structures to eliminate redundant work**
  - LineIndex: Eliminated 46× content cloning across all rules
  - Jinja template ranges: Pre-computed once instead of O(n×m) scanning
  - Table blocks: Computed once instead of 4× independent scans per document
  - HTML comment ranges: Pre-computed with 50-70x speedup
  - Code block line mapping: Optimized with binary search instead of linear scan
  - Autodoc blocks (MkDocs): Pre-computed to avoid O(n²) scaling

- **Optimize link and image parsing with binary search**
  - Replaced linear search with binary search for code span checks
  - Faster link/image parsing across all reference-based rules

- **Replace regex with byte-level parsing for better performance**
  - List detection: Manual byte scanning instead of regex
  - Blockquote prefix: Byte-level parsing instead of regex
  - Line info parsing: Eliminated redundant blockquote prefix parsing

- **Streaming parser architecture**
  - Replaced AST parsing with pulldown-cmark streaming for lower memory overhead
  - Better scalability for very large documents

- **MD046 optimization**
  - Pre-compute list/tab contexts
  - Use ctx.code_blocks instead of independent detection

### Benchmarks

**vs Previous Version (v0.0.168):**

- Rust Book (478 files): 2,646ms → 269ms (9.8x faster)
- Stress Test (10,514 lines): 9,987ms → 187ms (53.4x faster)
- PyO3 (76 files): 2,004ms → 262ms (7.6x faster)

**vs markdownlint-cli2 (industry standard):**

- Rust Book: 10.3s vs 0.35s (29.4x faster)
- PyO3: 4.4s vs 0.26s (16.9x faster)

**Current Performance:**

- 0.7ms per file (Rust Book)
- 6.3x parallelization efficiency
- Zero O(n²) algorithmic bottlenecks remaining

### Added

- **MDX and Quarto flavor support**
  - New flavors: `MarkdownFlavor::MDX` and `MarkdownFlavor::Quarto`
  - JSX component handling: Skip linting inside JSX elements
  - ESM import/export support: Ignore JavaScript import/export statements
  - Quarto code chunk support: Recognize `{r}`, `{python}` chunk delimiters
  - Essential for modern React-based documentation and data science workflows

### Fixed

- **MD011: Intelligent URL vs text detection in reversed links**
  - Smarter classification of link components as URL or text
  - Reduces false positives in edge cases like `(Generic<T>)[link]`
  - Correctly handles `(http://url)[text]` vs `(text)[#anchor]`
  - Improved heuristics for ambiguous single-word patterns

- **MD013: Preserve HTML blocks in list items during reflow**
  - HTML blocks inside list items are now preserved during auto-fix
  - Prevents broken indentation and tag structure
  - Better handling of complex nested content

### Changed

- Architecture improvements for pre-computation pattern
  - LintContext now owns shared data structures
  - Rules consume pre-computed data instead of duplicating work
  - Consistent binary search APIs for range lookups
  - Foundation for future optimizations

## [0.0.168](https://github.com/rvben/rumdl/compare/v0.0.167...v0.0.168) - 2025-10-28

### Added

- **CLI: Support for Quarto (.qmd) and RMarkdown (.rmd/.Rmd) files**
  - Added support for `.qmd` (Quarto), `.rmd` and `.Rmd` (RMarkdown) file extensions
  - Enables markdown linting for data science and scientific documentation workflows
  - Particularly useful for Jupyter-based publishing and reproducible research documents

- **LSP: will_save_wait_until for proper auto-fix on save**
  - Implemented LSP `textDocument/willSaveWaitUntil` capability
  - Provides proper auto-fix on save support in compatible editors
  - More reliable than `textDocument/didSave` approach
  - Ensures fixes are applied before file is actually saved to disk

- **MD033: LSP Quick Fix to remove HTML tags while keeping content**
  - New code action removes HTML opening and closing tags while preserving inner content
  - Helps convert inline HTML to plain text when needed
  - Available through editor Quick Fix menu (Ctrl+. or Cmd+.)

### Fixed

- **MD013: Skip auto-fix for list items containing HTML tags**
  - Prevents broken auto-fix when HTML tags are present in list items
  - HTML structure (indentation, tag hierarchy) is now preserved
  - Errors are still reported but no destructive fix is applied
  - Pragmatic solution until full HTML-aware reflow is implemented
  - Fixes issues where tags like `</details>` were split or indentation was lost

- **MD013: Fix incorrect sentence splitting after abbreviations in sentence-per-line mode**
  - No longer incorrectly splits sentences after common abbreviations (e.g., etc., i.e., Dr., Mr.)
  - Improved sentence detection algorithm for better accuracy
  - Prevents unwanted line breaks in the middle of sentences

- **MD013: Prevent autolinks from being parsed as HTML tags**
  - Autolinks like `<https://example.com>` are no longer treated as HTML
  - Fixes false positives in HTML detection that could skip auto-fix unnecessarily
  - Properly distinguishes between markdown autolinks and actual HTML tags

- **MD013: Prevent content duplication in sentence-per-line reflow**
  - Fixed bug where content could be duplicated during paragraph reflow
  - Ensures each sentence appears exactly once in reflowed output
  - Improves reliability of auto-fix in sentence-per-line mode

- **MD013: Improve sentence-per-line error messages and highlighting**
  - Better error messages that clearly indicate sentence-per-line violations
  - More accurate highlighting of problematic text
  - Helps users understand what needs to be fixed

- **MD013: Skip template directives at paragraph start in sentence-per-line mode**
  - Template directives (like `{{ variable }}`) at start of paragraphs no longer cause issues
  - Prevents false positives in templated markdown files
  - Improves compatibility with static site generators and template engines

- **MD013: Treat template directives as paragraph boundaries**
  - Template directives now properly separate paragraphs during reflow
  - Prevents template syntax from being joined with regular content
  - Better handling of mixed template and markdown content

- **MD013: Join single-sentence paragraphs in sentence-per-line mode**
  - Single-sentence paragraphs that span multiple lines are now properly joined
  - Fixes issues where short paragraphs were incorrectly flagged
  - Improves consistency of sentence-per-line formatting

- **MD013: Handle multiple spaces and multi-line paragraphs in sentence-per-line mode**
  - Better handling of paragraphs with inconsistent spacing
  - Multi-line paragraphs are now correctly reflowed
  - Fixes edge cases in whitespace handling

- **MD052: Preserve backtick-wrapped patterns with dots in MkDocs mode**
  - Backtick-wrapped references like `` `[foo.bar]` `` now preserve dots in slugs
  - Matches MkDocs behavior of treating code-wrapped text literally
  - Prevents false positives for code examples in documentation

- **MD052: Support Pandoc citations and inline footnotes in RMarkdown/Quarto**
  - Recognizes Pandoc citation syntax: `[@citation]`, `@citation`, `[-@citation]`
  - Recognizes inline footnote syntax: `^[footnote text]`
  - No longer treats these as reference-style links
  - Essential for academic and scientific writing in RMarkdown and Quarto

- **MD033: Only report opening HTML tags, not closing tags**
  - MD033 violations now only report the opening tag of an HTML element
  - Reduces noise in linting output (one violation per element vs two)
  - Closing tags like `</div>` are no longer separately reported
  - Makes HTML-related warnings clearer and less redundant

- **MD018: Skip CSS selectors and JS code inside HTML blocks**
  - CSS selectors like `#slide-1` inside `<style>` tags no longer trigger MD018
  - JavaScript code inside `<script>` tags is properly ignored
  - Prevents false positives for Quarto and RMarkdown files with embedded HTML/CSS/JS
  - Particularly important for interactive documents and custom styling

- **MD012: Enforce exactly 1 newline at EOF and clean LSP logging**
  - Files now must end with exactly one newline character (not zero, not two)
  - Aligns with POSIX standard and common editor behavior
  - Improved LSP logging with less noise

- **CI: Use cargo run instead of release binary in rumdl pre-commit hook**
  - Pre-commit hooks now use `cargo run` for more reliable execution
  - Prevents issues with stale release binaries during development
  - Better integration with cargo workflow

- **Schema: Allow root-level rule sections like [MD013] in config validation**
  - Configuration schema now correctly allows `[MD013]` style sections
  - Fixes false validation errors for valid TOML config
  - Better compatibility with common configuration patterns

### Changed

- **Refactor: Detect HTML blocks before parsing headings**
  - Reordered LintContext initialization to detect HTML blocks first
  - Headings are no longer detected inside HTML blocks (like `<style>` or `<script>`)
  - Architectural improvement that prevents multiple false positives
  - Benefits MD018 and other heading-related rules
  - More correct parsing aligned with markdown specifications

- **Refactor: Use filtered_lines() for front-matter handling in MD011 and MD012**
  - Improved front-matter handling using consistent filtered_lines API
  - Better code reuse and maintainability
  - More reliable front-matter detection across rules

## [0.0.167](https://github.com/rvben/rumdl/compare/v0.0.166...v0.0.167) - 2025-10-24

### Added

- **Configuration validation with fuzzy-match suggestions**
  - Comprehensive unknown key detection for `.rumdl.toml` and `pyproject.toml`
  - Intelligent "did you mean?" suggestions using Levenshtein distance algorithm
  - File path context in validation warnings for easy debugging
  - Catches typos in global options, rule names, and rule options
  - Example: `line-length` → suggests `line-length`, `reflw` → suggests `reflow`
  - Zero-dependency implementation with configurable similarity threshold
  - Helps users catch configuration mistakes before they cause confusion

- **MD053: Support for community comment-style references**
  - Recognizes and ignores reference-style link syntax used as comments
  - Supports widely-used patterns: `[//]: # (comment)`, `[comment]: #`, `[note]: #`, `[todo]: #`, `[fixme]: #`, `[hack]: #`
  - Any reference with just `#` as URL is treated as a comment
  - While not in CommonMark/GFM specs, used across 23+ markdown implementations
  - Complements HTML comments with a less HTML-like syntax option
  - Improves compatibility with existing markdown practices

- **MD013: `line-length = 0` to disable all line length checks**
  - Setting `line-length = 0` now completely disables MD013 rule
  - Provides explicit way to turn off line length validation entirely
  - More intuitive than previous workarounds
  - Useful when line length management is handled by other tools or not desired

- **MD051: mdbook template support**
  - Added detection and slug generation for mdbook templates
  - Recognizes `{{#template path/to/file.md}}` syntax
  - Properly generates GitHub-compatible slugs for template-included headings
  - Improves compatibility with mdbook documentation projects

- **LSP: Manual "Reflow paragraph" code action for MD013 warnings**
  - New code action available for MD013 line length warnings when auto-reflow is disabled
  - Allows users to manually reflow specific paragraphs without enabling global reflow in config
  - Appears as "Reflow paragraph" in Quick Fix menu (not marked as preferred, so won't trigger on save)
  - Intelligently detects paragraph boundaries and reflows entire paragraph, not just the flagged line
  - Respects line length limit from warning message or defaults to 80 characters
  - Provides a way to try paragraph reflow before committing to enabling it globally
  - Gives users fine-grained control over which paragraphs to reflow

### Fixed

- **LSP: Preserve trailing newline in reflow action**
  - Manual reflow code action now correctly preserves trailing newlines
  - Prevents unwanted file modifications from reflow operations
  - Maintains document structure integrity

- **LSP: Improve logging and resolve auto-fix issues**
  - Enhanced LSP server logging for better debugging
  - Resolved various auto-fix edge cases and reliability issues

- **MD051: Correct GitHub slug generation for angle brackets**
  - Fixed incorrect slug generation for headings containing angle brackets
  - Now properly handles special characters in anchor generation
  - Improves accuracy of link validation for complex headings

### Changed

- **MD033: Remove unhelpful message suffix**
  - Simplified warning messages for inline HTML detection
  - Removed redundant information to reduce noise
  - Cleaner, more focused error messages

- **Code cleanup: Remove dead code**
  - Removed unused `LinkImageStyle` enum from MD054
  - General refactoring to improve maintainability
  - Fixed clippy warnings

### Documentation

- **MD033: Document mdbook use case for semantic HTML**
  - Added documentation about using semantic HTML in mdbook projects
  - Clarifies when and why inline HTML might be intentionally used
  - Helps users understand legitimate use cases for HTML in markdown

## [0.0.166](https://github.com/rvben/rumdl/compare/v0.0.165...v0.0.166) - 2025-10-22

### Added

- **MD013: `paragraphs` field to control paragraph line length checks** (resolves #121)
  - New boolean config field `paragraphs` (defaults to `true`) allows disabling line length warnings for paragraph text
  - Enables sentence-per-line formatting workflows without line length validation noise
  - Still checks headings, tables, code blocks, blockquotes, and HTML when `paragraphs: false`
  - Useful for semantic line breaks where sentence length is determined by content, not arbitrary limits
  - Example configuration:

    ```yaml
    MD013:
      paragraphs: false  # Don't warn about long paragraphs
      code-blocks: true  # Still check code blocks
      tables: true       # Still check tables
      reflow: true
      reflow-mode: "sentence-per-line"
    ```

## [0.0.165](https://github.com/rvben/rumdl/compare/v0.0.164...v0.0.165) - 2025-10-21

### Fixed

- **MD040: Always preserve indentation when adding language tags** (fixes #122)
  - The MD040 rule was incorrectly removing indentation from code blocks when adding language tags
  - This broke list structure when code blocks were part of list items
  - Root cause: The fix logic had conditional behavior that would remove indentation for "standalone" code blocks
  - Now always preserves original indentation regardless of context
  - Removed 50+ lines of unnecessary `is_in_nested_context()` helper logic
  - Added comprehensive tests for various indentation scenarios (0, 2, 4, 6 spaces)

### Added

- **Conventional Commits validation hook**: Git commit-msg hook validates commit message format
  - Enforces Conventional Commits specification for all commits
  - Provides helpful error messages for invalid formats
  - Ensures consistent commit history for changelog generation

- **Automated changelog generation with git-cliff**:
  - Added `make changelog-draft` for previewing CHANGELOG updates
  - Semi-automated workflow: generate draft, enhance with details, commit
  - Conventional Commits integration for automatic categorization

### Changed

- **Pre-push hook optimization**: Use dev profile instead of full suite for faster testing
  - Prevents pre-push hook from hanging on slower machines
  - Maintains adequate test coverage while improving developer experience

## [0.0.164](https://github.com/rvben/rumdl/compare/v0.0.163...v0.0.164) - 2025-10-21

### Added

- **File-Level Caching (Ruff-inspired)**: Dramatic performance improvements for repeat runs
  - Blake3-based content hashing for fast cache lookups
  - Automatic cache invalidation on content, config, or version changes
  - Cache stored in `.rumdl-cache/{version}/{hash}.json`
  - CLI flags: `--no-cache` to disable, `--cache-dir` to customize location
  - Enabled by default for instant subsequent runs

- **Thread-Safe Parallel Caching**: Best of both worlds - parallelization AND caching
  - Implemented Arc<Mutex<LintCache>> for safe cache sharing across threads
  - Mutex locked ONLY for brief cache get/set operations
  - Full parallelization during expensive linting operations
  - Matches Ruff's architecture for optimal performance

- **Convergence Detection**: Added hash-based detection to identify when fixes have stabilized
  - Stops iteration when content hash remains unchanged
  - More efficient than counting rule applications
  - Returns convergence status in fix results

- **Convergence Failure Warnings**: Report when auto-fix doesn't converge (Ruff-style)
  - Warns if 100 iteration limit reached without convergence
  - Shows rule codes involved in potential infinite loop
  - Encourages bug reports for convergence failures
  - Available via `RUMDL_DEBUG_FIX_PERF` environment variable

### Changed

- **Auto-fix Iteration**: Automatic iteration until convergence (fixes #88)
  - `--fix` now automatically iterates up to 100 passes until content stabilizes (same as Ruff)
  - No need to manually re-run `rumdl check --fix` multiple times
  - Hash-based convergence detection prevents unnecessary iterations
  - Significantly improves user experience for multi-pass fix scenarios

- **Unified Linting Architecture**: Removed ~60 lines of duplicate linting logic
  - Refactored `process_file_collect_warnings` to use `process_file_inner`
  - Single code path for all file processing
  - Cache works for ALL output formats (text, JSON, GitLab, SARIF, JUnit)

- **Parallel File Processing for Fix Mode**: 4.8x speedup on multi-file fixes
  - Previously fix mode was always sequential
  - Now uses parallel processing when safe (multiple independent files)
  - Each file processes all its fix iterations independently

### Fixed

- **Multi-pass Fixes**: No longer require manual re-runs to apply all possible fixes
  - Previously users had to run `rumdl check --fix` multiple times
  - Now automatically handles dependent rule fixes in single command
  - Examples: MD010 (tabs) before MD007 (list indent), MD013 (line length) before MD009 (trailing spaces)

- **Cache Correctness**: Include enabled rules in cache key (Ruff-style)
  - Cache now respects `--enable`/`--disable` CLI flags
  - Different rule configurations create separate cache entries
  - Prevents incorrect cached results when switching rule sets
  - Changed `LintWarning.rule_name` from `Option<&'static str>` to `Option<String>` for proper serialization

- **Cache Parallelization**: Cache now works correctly with parallel processing
  - No mutex contention during parallel file processing
  - All output formats benefit from caching (previously only JSON/GitLab/SARIF/JUnit)

### Performance

- **Single file with cache**: 943ms → 7ms (135x faster)
- **Multi-file (21 files) cold cache**: 14.4s → 4s (parallel processing)
- **Multi-file (21 files) warm cache**: 14.4s → 0.019s (757x faster!)
- **JSON format (17 files) with cache**: 13.9s → 60ms (231x faster)

## [0.0.163](https://github.com/rvben/rumdl/compare/v0.0.162...v0.0.163) - 2025-10-20

### Changed

- **MD024**: Default `siblings_only` to true for better usability
  - Multiple headings with same text now only flagged if they're direct siblings
  - Reduces false positives in documents with common section headings
  - More intuitive default behavior matching common use cases

### Fixed

- **MD013**: Enforce line length in sentence_per_line mode (fixes #111)
  - Previously, sentence_per_line mode completely ignored line_length setting
  - Now warns about single sentences exceeding configured line_length
  - No auto-fix for long single sentences (requires manual rephrasing)
  - Still auto-fixes multi-sentence lines by splitting on sentence boundaries
  - Cleaned up warning messages by removing verbose parentheticals
  - Maintains semantic integrity (won't split mid-sentence) while respecting configured line_length

- **HTML Comments**: Complete fix to ignore all content inside HTML comments (fixes #119, #20)
  - All rules now properly ignore content within HTML comment blocks (`<!-- ... -->`)
  - Added `in_html_comment` field to `LineInfo` for comprehensive tracking
  - Extended filtered lines API with `skip_html_comments()` method
  - Updated MD013, MD049, and other rules to skip HTML comment content
  - Prevents false positives from commented-out markdown (MD013, MD049, MD005, MD006, MD039, MD042)
  - Better handling of multi-line HTML comments across all linting rules

- **MD046**: Resolve false positives from Issue #118
  - Fixed incorrect flagging of valid code block syntax
  - Improved code block style detection accuracy

- **MD050**: Resolve false positives from Issue #118
  - Fixed incorrect strong style detection in edge cases
  - Better handling of emphasis patterns

- **Tests**: Fixed sentence_per_line_detection test assertion
  - Updated test to match simplified warning message from MD013
  - Test was expecting verbose message after message was simplified in earlier commit

## [0.0.162](https://github.com/rvben/rumdl/compare/v0.0.161...v0.0.162) - 2025-10-16

### Added

- **Filtered Line Iterator Architecture**: New infrastructure for rule implementation
  - Provides consistent interface for filtering out front matter, code blocks, and HTML blocks
  - Eliminates manual context checking in individual rules
  - Improves code maintainability and reduces duplication
  - Enables easier implementation of new rules

### Fixed

- **MD052**: Skip code blocks in blockquotes when checking references
  - Prevents false positives for reference syntax inside code blocks within blockquotes
  - Properly handles nested markdown structures

- **MD034**: Skip URLs in front matter
  - URLs in YAML/TOML/JSON front matter no longer flagged as bare URLs
  - Improves compatibility with static site generators

- **Tests**: Fixed flaky `profiling::tests::test_concurrent_access` test
  - Added `#[serial_test::serial]` attribute to prevent race conditions
  - Ensures reliable test execution in CI/CD environments

- **Documentation**: Build badge now displays correctly

### Performance

- **MD005**: Optimized continuation detection from O(n²) to O(n)
  - Dramatically faster processing of documents with many list items
  - Eliminates redundant line scanning

- **General**: Consolidated multiple `line_info()` calls for same line
  - Reduced redundant lookups across multiple rules
  - Improved overall linting performance

### Changed

- **Internal Refactoring**: Eliminated manual checks across all rules
  - Removed manual front matter detection from individual rules
  - Removed manual code block detection from individual rules
  - Removed manual HTML block detection from individual rules
  - All rules now use centralized filtering infrastructure

### Documentation

- **Per-File-Ignores**: Added comprehensive documentation for per-file-ignores feature
  - Detailed usage examples with glob patterns
  - Integration with both `.rumdl.toml` and `pyproject.toml`

## [0.0.161](https://github.com/rvben/rumdl/compare/v0.0.160...v0.0.161) - 2025-10-15

### Added

- **MD013**: Support for backslash hard line breaks for mdformat compatibility (closes #110)
  - Backslash (`\`) at end of line now recognized as hard break alongside two-space breaks
  - Original hard break format (backslash or spaces) preserved during reflow operations
  - Segment-based reflow correctly handles both hard break types
  - Comprehensive test coverage including mdformat compatibility tests
  - Enables seamless migration from mdformat to rumdl

### Fixed

- **MD029**: Recognize properly indented nested content as list continuation
  - Nested list items and paragraphs within list items now correctly identified
  - Improved detection of list item boundaries
  - Better handling of complex list structures

- **MD013**: Preserve semantic line breaks and fix false positives in normalize mode
  - Semantic line breaks (intentional breaks for readability) now preserved
  - Reduced false positives when lines are intentionally kept short
  - Better detection of paragraph boundaries in normalize mode

- **MD044**: Invert code-blocks logic to match MD013 and change default to false
  - Parameter logic now consistent: `true` = check code blocks, `false` = skip code blocks
  - Default changed to `false` (skip code blocks) for better user experience
  - Aligns with MD013's code block handling for consistency across rules

## [0.0.160](https://github.com/rvben/rumdl/compare/v0.0.159...v0.0.160) - 2025-10-15

### Fixed

- **Configuration**: Fixed `rumdl init --pyproject` command to no longer create `.rumdl.toml` file
  - The command now correctly only adds rumdl configuration to `pyproject.toml`
  - Prevents confusion from having duplicate configuration files

- **MD044**: Corrected field name in templates and documentation
  - Fixed inconsistency in proper names configuration
  - Improved accuracy of documentation examples

- **Configuration System**: Added field aliases and validation warnings for all rules
  - Better backwards compatibility with alternative field names
  - Helpful warnings guide users to correct configuration syntax
  - Improved user experience when migrating configurations

## [0.0.159](https://github.com/rvben/rumdl/compare/v0.0.158...v0.0.159) - 2025-10-14

### Added

- **JSON Schema Generation**: New `rumdl schema` subcommand for generating JSON schema from configuration
  - `rumdl schema generate` - Generate/update the schema file
  - `rumdl schema check` - Verify schema is up-to-date (used in CI)
  - `rumdl schema print` - Print schema to stdout
  - Schema automatically generated from Rust types using `schemars`
  - Prepared for SchemaStore submission to enable IDE autocomplete/validation

### Fixed

- **MD051 False Positives**: Fixed incorrect handling of backtick headings with angle brackets
  - Previously treated `<FILE>` inside backticks as HTML tags and stripped them
  - Now correctly processes headings like `` `import <FILE> [OPTIONS]` `` → `import-file-options`
  - Removed premature `strip_html_tags()` call; anchor algorithms now handle both markdown and HTML correctly
  - Added regression tests for backtick headings with special characters
  - Fixes false positives in README.md table of contents

### Changed

- **Code Cleanup**: Removed unused `generate_schema` binary (functionality moved to `rumdl schema` subcommand)

## [0.0.158](https://github.com/rvben/rumdl/compare/v0.0.157...v0.0.158) - 2025-10-14

### Fixed

- **CRLF Line Ending Support**: Fixed byte position calculations in multiple rules for Windows-style line endings
  - Fixed MD034, MD046, MD057 byte position calculations
  - Fixed MD037, MD049, MD011 byte position calculations
  - Fixed MD050, MD037, MD010, MD026 byte position calculations
  - Fixed code_block_utils byte position calculation in `is_in_code_span`
  - All rules now correctly handle CRLF line endings in fixes and diagnostics

- **Test Stability**: Fixed flaky tests with dependency injection pattern
  - Eliminated race conditions from parallel test execution
  - Tests no longer modify global environment variables
  - Added `serial_test` crate for unavoidable global operations
  - All 1731 tests now pass reliably in parallel execution

### Changed

- **Code Architecture**: Major refactoring to improve maintainability
  - Extracted `formatter` module (397 lines) - output formatting logic
  - Extracted `watch` module (491 lines) - watch mode functionality
  - Extracted `file_processor` module (792 lines) - file processing logic
  - Extracted `stdin_processor` module (212 lines) - stdin handling
  - main.rs reduced from 3268 to 1394 lines (57% reduction)
  - Improved code organization and testability

- **Line Ending Handling**: Refactored line ending preservation
  - Line ending detection and normalization now at I/O boundaries
  - Internal code always works with consistent LF line endings
  - More efficient: 1 normalization per file instead of per-rule
  - Cleaner separation of concerns
  - Simplified MD047, MD012, MD022 to always use LF internally
  - Removed unnecessary line ending detection from rules
  - Added comprehensive end-to-end CRLF tests

### Removed

- **Legacy Fix Implementation**: Removed deprecated fix wrapper functions
  - Removed `apply_fixes()` wrapper
  - Removed `apply_fixes_stdin_coordinated()` wrapper
  - Removed `apply_fixes_stdin()` legacy implementation
  - Removed `RUMDL_NO_FIX_COORDINATOR` environment variable
  - Fix Coordinator is now the only fix strategy (3 weeks stable, ~75% faster)

## [0.0.157](https://github.com/rvben/rumdl/compare/v0.0.156...v0.0.157) - 2025-10-13

### Changed

- **Removed legacy fix implementation** - Removed old single-pass fix implementation and `RUMDL_NO_FIX_COORDINATOR` environment variable. Fix Coordinator is now the only fix strategy, providing ~75%
  faster fixes with better coverage.

### Added

- **MD042**: Full support for MkDocs paragraph anchors (#100)
  - Recognize Python-Markdown `attr_list` extension syntax: `[](){ #anchor }`
  - Support for both anchor IDs (`#id`) and CSS classes (`.class`)
  - Support optional colon syntax: `[](){: #anchor }`
  - UTF-8 boundary validation and DoS prevention (500 char limit)
  - 28 comprehensive tests covering edge cases
  - Complete documentation with links to official Python-Markdown specs
  - References: [attr_list](https://python-markdown.github.io/extensions/attr_list/), [mkdocs-autorefs](https://mkdocstrings.github.io/autorefs/)

- **MD042**: Smart URL detection in empty links (#104)
  - When link text looks like a URL (e.g., `[https://example.com]()`), use it as the destination
  - Supports <http://>, <https://>, <ftp://>, ftps:// protocols
  - More intelligent fixes than placeholder URLs

- **Always respect exclude patterns by default** (#99)
  - Exclude patterns now always respected, even for explicitly provided files
  - Matches behavior of ESLint, Pylint, Mypy
  - Added `--no-exclude` flag to disable all exclusions when needed
  - LSP support for exclude patterns
  - Shows warnings with actionable hints when excluding files

- **Hidden directory scanning** (#102)
  - Now scans hidden directories (like `.documentation`) by default
  - More thorough markdown file discovery

### Fixed

- **MD033**: Code blocks in blockquotes false positives (#105)
  - Fixed incorrect flagging of HTML tags inside fenced code blocks within blockquotes
  - Properly strips blockquote markers before detecting fence markers
  - 25 new tests covering nested blockquotes and edge cases

- **MD034**: Empty link construct false positives (#104)
  - Fixed incorrect flagging of URLs in `[url]()` and `[url][]` patterns
  - Prevents text corruption during formatting
  - Added patterns to properly exclude empty link constructs

- **MD042**: Improved fix quality
  - Removed "useless" placeholder fixes that just create new problems
  - Only provides fixes when we have enough information for valid links
  - No longer auto-fixes `[]()` or `[text]()` with placeholders

### Changed

- **BREAKING**: Exclude patterns now always respected by default
  - Previously: `--force-exclude` flag needed to respect excludes for explicit files
  - Now: Excludes always respected by default
  - Migration: Use `--no-exclude` flag if you need the old behavior

## [0.0.156](https://github.com/rvben/rumdl/compare/v0.0.154...v0.0.156) - 2025-10-08

### Fixed

- **Build**: Removed feature-gated benchmark binaries that were causing unnecessary reinstalls
  - Benchmark binaries now only built when explicitly requested
  - Reduces package size and installation time

## [0.0.155] - 2025-10-08

### Fixed

- **PyPI Package**: Fixed package structure by removing unused cdylib and dependencies
  - Removed unnecessary C dynamic library configuration
  - Cleaner Python package distribution

## [0.0.154](https://github.com/rvben/rumdl/compare/v0.0.153...v0.0.154) - 2025-10-08

### Fixed

- **MD013**: Implemented segment-based reflow to preserve hard breaks
  - Properly handles double-space line breaks
  - Integration tests updated for new behavior

### Performance

- **MD034**: Reuse buffers to reduce per-line allocations
- **MD005**: Eliminate LineIndex creation overhead
- **MD030**: Eliminate O(n²) complexity by caching line collection

### Documentation

- Organized LintContext optimization documentation

## [0.0.153](https://github.com/rvben/rumdl/compare/v0.0.152...v0.0.153) - 2025-10-07

### Performance

- **Major optimization**: 54 rules now use LintContext character frequency caching
  - Significant performance improvement across the board
  - Reduced redundant scanning of document content

- **MD051**: Optimized link fragment validation
  - Faster processing of heading anchors and fragments

### Fixed

- **MD013**: Improved nested list handling in reflow mode
  - Better preservation of list structure during reformatting

## [0.0.152](https://github.com/rvben/rumdl/compare/v0.0.151...v0.0.152) - 2025-10-06

### Fixed

- **MD013**: Multi-paragraph list reflow improvements and refactoring
  - Better handling of complex list structures
  - More reliable paragraph detection within lists

## [0.0.151](https://github.com/rvben/rumdl/compare/v0.0.149...v0.0.151) - 2025-10-05

### Fixed

- **MD007**: Fixed tab indentation and cascade behavior
  - Properly handles tabs in list indentation
  - Correct cascade behavior matching markdownlint

## [0.0.150] - 2025-10-04

### Fixed

- **MD007**: Multiple fixes for list indentation
  - Correct blockquote list handling
  - Fixed text-aligned indentation to match markdownlint cascade behavior
  - Updated test expectations for cascade behavior

## [0.0.149](https://github.com/rvben/rumdl/compare/v0.0.148...v0.0.149) - 2025-10-03

### Added

- **Configuration**: JSON Schema for rumdl.toml configuration (#89)
  - IDE autocomplete and validation support
  - Better configuration documentation

- **Configuration**: Per-file rule ignores (#92)
  - Glob pattern support for ignoring rules on specific files
  - Example: `[per-file-ignores] "docs/*.md" = ["MD013"]`

## [0.0.148](https://github.com/rvben/rumdl/compare/v0.0.147...v0.0.148) - 2025-10-02

### Fixed

- **MD042**: Display improvements
  - Show exact source text in error messages
  - Correct display of shorthand reference links

- **MkDocs**: Strip backticks from MkDocs auto-references (#97)
  - Prevents false positives on `` [`module.Class`][] `` patterns

## [0.0.147](https://github.com/rvben/rumdl/compare/v0.0.146...v0.0.147) - 2025-10-01

### Added

- **MkDocs**: Added mkdocstrings support (#94)
  - Recognizes mkdocstrings YAML options
  - Multiple rules migrated to use LintContext for better MkDocs handling

### Fixed

- **MD041**: Removed auto-fix capability (#93)
  - Auto-fixing front-heading violations was unreliable
  - Now only reports issues without attempting fixes

- **MD026**: Corrected documentation to match implementation (#95)
  - Documentation now accurately reflects punctuation handling

- **Jinja2**: Added Jinja2 template support (#96)
  - Prevents false positives in template syntax
  - Better support for MkDocs projects using Jinja2

- **MD013**: Prevent false positives for already-reflowed content
  - Smarter detection of intentional line breaks

- **MD034**: Properly excludes URLs/emails in code spans and HTML
  - No more false positives on inline code URLs

- **MD054**: Fixed column indexing bug
  - Correct error position reporting

- **MD033 & MD032**: Resolved false positives (#90, #91)
  - More accurate HTML tag detection
  - Better handling of code blocks

## [0.0.146](https://github.com/rvben/rumdl/compare/v0.0.145...v0.0.146) - 2025-09-24

### Added

- **Fix Coordinator**: New intelligent fix system as default behavior (#88)
  - ~75% faster execution on large files (15.6s vs 60.7s for OpenAPI spec)
  - ~90% of issues fixed in single pass (vs 2-3 passes previously required)
  - Topological sort ensures optimal rule ordering based on dependencies
  - Handles cyclic dependencies gracefully
  - Opt-out available via RUMDL_NO_FIX_COORDINATOR=1
  - Debug output available via RUMDL_DEBUG_FIX_PERF=1

### Changed

- Fix mode now uses Fix Coordinator by default for dramatic performance gains
- Fix strategy prioritizes intelligent ordering over bulk fixes

### Performance

- First pass: 87% faster than v0.0.141, 74% faster than v0.0.143
- Completes 3 full passes (35.5s) faster than v0.0.141 does single pass (115.6s)
- Reduces LintContext creations through intelligent batching

## [0.0.145](https://github.com/rvben/rumdl/compare/v0.0.144...v0.0.145) - 2025-09-23

### Fixed

- **MD032**: Refined to handle nested code blocks correctly
- Various CI test failures and compatibility improvements

## [0.0.144](https://github.com/rvben/rumdl/compare/v0.0.142...v0.0.144) - 2025-09-22

## [0.0.142](https://github.com/rvben/rumdl/compare/v0.0.141...v0.0.142) - 2025-09-20

### Fixed

- **MD013**: Refactored to emit warning-based fixes for LSP compatibility (#79)
  - MD013 reflow now works correctly when using LSP formatting in editors like Helix
  - Generates proper warning-based fixes with byte ranges instead of document transforms
  - Preserves trailing newlines and handles multi-line list items correctly

## [0.0.141](https://github.com/rvben/rumdl/compare/v0.0.140...v0.0.141) - 2025-09-15

### Added

- **MD013**: New normalize mode for combining short lines in paragraphs (related to #76)
  - Added `reflow_mode` configuration with "default" and "normalize" options
  - Normalize mode combines short lines to use the full configured line length
  - Enables bulk removal of manual line breaks by setting high line_length with normalize mode
  - Preserves markdown structure (lists, code blocks, tables, hard breaks)

### Fixed

- **MD013**: Fixed multi-line list item handling to avoid extra spaces when combining
- **MD012**: Fixed line number reporting for EOF blank lines
- **LSP**: Return null instead of empty array when no formatting available (related to #79)
- **MD038**: Resolved false positives and added regression tests

## [0.0.140](https://github.com/rvben/rumdl/compare/v0.0.139...v0.0.140) - 2025-09-11

### Fixed

- **LSP**: Support formatting documents without textDocument/didOpen (related to #79)
  - Added lazy loading with disk fallback for unopened documents
  - Editors like Helix can now format files without opening them first
  - Implemented DocumentEntry structure to track document source and version
  - Added intelligent caching for disk-loaded documents
  - Maintains full compatibility with traditional LSP clients (VS Code)

- **MD051**: Fixed false positives in large documents with multiline inline code spans
  - Multiline inline code spans were incorrectly treated as code blocks
  - This caused headings after line ~600 to not be detected properly
  - Removed incorrect TOC detection logic that was causing issues

- **MD032**: Fixed false positive for sequential ordered list continuations
  - Sequential ordered list items (1., 2., 3.) no longer incorrectly flagged
  - Added proper detection for list continuations vs separate lists
  - Improved handling of lists interrupted by code blocks

- **MD052**: Fixed false positive for literal brackets in backticks
  - Text like `[from ...]` in inline code no longer flagged as broken reference
  - Added workaround for multiline code span detection issues
  - Properly distinguishes between literal text and reference links

- **Documentation**: Added comprehensive inline configuration documentation
  - Created detailed guide for rumdl-disable/enable comment syntax
  - Documented all supported inline configuration formats
  - Added examples for disabling rules per line, block, and file

- **Fix Counting**: Corrected issue where unfixable warnings were counted as fixed
  - MD013 warnings in table cells now correctly reported as unfixable
  - Fix count now reflects actual fixes applied, not total warnings

## [0.0.139](https://github.com/rvben/rumdl/compare/v0.0.138...v0.0.139) - 2025-09-09

### Fixed

- **UTF-8 Handling**: Fixed panic when processing files with multi-byte UTF-8 characters (fixes #85)
  - Added proper character boundary checking in code block detection
  - Prevents string slicing panics with German umlauts (ä, ö, ü) and other multi-byte characters
  - Added comprehensive test coverage for various international scripts

- **MD038**: Fixed false positives caused by escaped backticks (fixes #77)
  - Escaped backticks (`\``) no longer create phantom code spans
  - Implemented two-pass algorithm to properly handle escaped characters
  - Reduced false positive count from 179 to 0 in affected documents

- **MD032**: Improved markdownlint compatibility and edge case detection (fixes #77)
  - Changed default configuration to match markdownlint (no blank lines around lists in blockquotes)
  - Added detection for ordered lists starting with numbers other than 1
  - Better compliance with CommonMark specification for list formatting

- **Code Block Detection**: Fixed critical bug where lines after code blocks were marked as inside them
  - Corrected fenced code block end position to include the newline after closing fence
  - Prevented code span detection from running inside fenced code blocks
  - Fixed MD051 false positives where headings after code blocks weren't detected
  - Eliminated invalid overlapping code spans that caused parsing errors

## [0.0.138](https://github.com/rvben/rumdl/compare/v0.0.137...v0.0.138) - 2025-09-05

### Fixed

- **LSP**: Fixed formatting to return empty array instead of null when no edits available (fixes #79)
  - Helix editor now properly receives LSP formatting responses
  - Added textDocument/rangeFormatting support for better editor compatibility
  - Fixed critical position calculation bug that could cause incorrect text edit ranges

## [0.0.137](https://github.com/rvben/rumdl/compare/v0.0.136...v0.0.137) - 2025-09-04

### Fixed

- **MD051**: Fixed GitHub anchor generation for headers with arrow patterns (fixes #82)
  - Headers like `WAL->L0 Compaction` now correctly generate `#wal-l0-compaction` anchors
  - Arrow patterns (`->`, `-->`) now convert to the correct number of hyphens based on surrounding spaces

## [0.0.136](https://github.com/rvben/rumdl/compare/v0.0.135...v0.0.136) - 2025-09-03

## [0.0.135](https://github.com/rvben/rumdl/compare/v0.0.134...v0.0.135) - 2025-09-03

## [0.0.134](https://github.com/rvben/rumdl/compare/v0.0.133...v0.0.134) - 2025-09-02

### Added

- **MD051**: HTML anchor tag support for any element with id/name attributes
  - Supports `<a>`, `<span>`, `<div>` and any other HTML element with id attribute
  - Case-sensitive matching for HTML anchors (case-insensitive for Markdown)
  - Handles multiple id attributes (only first is used per HTML spec)

### Fixed

- **MD007**: Implemented proper indentation style configuration for markdownlint compatibility
  - Added IndentStyle enum with TextAligned (default) and Fixed (markdownlint) modes
  - Auto-configures style="fixed" when loading from .markdownlint.yaml files
  - Resolves 5-space indentation detection issues (#77)
- **MD029**: Improved list numbering style compatibility
  - Added OneOrOrdered style (markdownlint default) accepting either all-ones or sequential
  - Changed default from Ordered to OneOrOrdered for better compatibility
- **MD050**: Fixed false positives for emphasis patterns inside HTML `<code>` tags
  - Patterns like `__pycache__`, `__init__` no longer flagged inside code elements
- **MD052**: Fixed reference checking to skip HTML content lines
  - Skip any line starting with '<' to match markdownlint behavior
  - Fixed regex to properly handle nested brackets in references like `[`Union[T, None]`]`
- **MD053**: Improved duplicate reference detection
  - Detect when same reference is defined multiple times
  - Handle case-insensitive duplicates per CommonMark spec
  - Remove overly aggressive filters that skip valid references
- **MD028**: Aligned with markdownlint behavior for blank lines in blockquotes
  - Flag all blank lines between blockquotes as ambiguous
  - Better distinguish blockquote separators from internal blank lines
- **MD005**: Fixed respect for MD007 configuration and nested list handling
- **MD006**: Skip validation for lists inside blockquotes where indentation is expected

## [0.0.133](https://github.com/rvben/rumdl/compare/v0.0.132...v0.0.133) - 2025-08-30

### Fixed

- **MD028/MD009**: Complete fix for rule conflict where MD028 and MD009 were "fighting each other" (fixes #66)
  - MD028 now only flags truly blank lines inside blockquotes, not `>` or `>` lines
  - MD009 simplified to remove special cases for empty blockquote lines
  - Both rules now correctly follow CommonMark specifications

## [0.0.132](https://github.com/rvben/rumdl/compare/v0.0.131...v0.0.132) - 2025-08-30

### Added

- **LSP**: Added "Fix all rumdl issues" code action for bulk fixes when multiple fixable diagnostics are present

## [0.0.131](https://github.com/rvben/rumdl/compare/v0.0.130...v0.0.131) - 2025-08-28

### Fixed

- **MD002**: Implemented markdownlint compatibility - MD002 no longer triggers when first heading is on the first line, regardless of level (fixes #65)
- **MD034**: Added support for multi-line MkDocs snippet blocks where markers appear on separate lines (fixes #70)

## [0.0.130](https://github.com/rvben/rumdl/compare/v0.0.129...v0.0.130) - 2025-08-27

### Fixed

- **MD052**: Fixed false positives with IPv6 URLs containing brackets (e.g., `http://[::1]:8080/path[0]`)
- **MD053**: Made rule warning-only, removed automatic fixes to prevent accidental removal of intentionally kept references (fixes #69)
- **MD009/MD028**: Resolved formatting loop between trailing spaces and blank blockquote lines
- **MD002/MD041**: Fixed interaction where MD002 incorrectly flagged documents starting with level-1 heading
- **MD011**: Prevented false positives with math-like expressions (e.g., `[0,1]`) outside code blocks
- **MD034**: Improved bare URL detection to avoid false positives with bracketed paths in URLs

## [0.0.129](https://github.com/rvben/rumdl/compare/v0.0.128...v0.0.129) - 2025-08-26

### Added

- **MkDocs Extended Support**: Enhanced MkDocs compatibility with PyMdown Extensions
  - Snippets syntax (`--8<--`) support (fixes #62)
  - Admonitions (`!!!`, `???`, `???+`) for collapsible note blocks
  - Tabs (`=== "Tab Name"`) for content organization
  - Footnotes (`[^ref]`) for reference-style citations
  - Cross-references and auto-doc blocks

### Fixed

- **MkDocs Validation**: Made validation more lenient to detect malformed syntax
- **Configuration Migration**: Fixed migration of multiple disabled rules from markdownlint config

## [0.0.128](https://github.com/rvben/rumdl/compare/v0.0.127...v0.0.128) - 2025-08-25

### Fixed

- **MD042/MD052**: Added support for simple identifiers in MkDocs auto-references

## [0.0.127](https://github.com/rvben/rumdl/compare/v0.0.126...v0.0.127) - 2025-08-25

### Added

- **MkDocs Support**: Added MkDocs markdown flavor (closes #63)
  - New `flavor = "mkdocs"` configuration option
  - MkDocs auto-references (e.g., `[class.Name][]`, `[module.function][]`) are no longer flagged as errors
  - MD042 and MD052 rules now recognize MkDocs-specific patterns
  - Type-safe enum implementation for better extensibility

### Fixed

- **MD005**: Dynamic indent detection to respect user's chosen pattern (fixes #64)
  - Analyzes existing document to detect 2-space vs 4-space indentation
  - Preserves user's indentation style instead of forcing a default

### Changed

- **Configuration**: Renamed MD013 'enable_reflow' to 'reflow' with backwards compatibility

## [0.0.126](https://github.com/rvben/rumdl/compare/v0.0.125...v0.0.126) - 2025-08-23

### Fixed

- **Build**: Fixed output filename collision warning during `cargo install` (#61)

## [0.0.125](https://github.com/rvben/rumdl/compare/v0.0.124...v0.0.125) - 2025-08-22

### Added

- **CLI**: Added `--stdin-filename` flag for better stdin processing
  - Specify filename when reading from stdin for better error messages
  - Enables MD057 (relative link checking) to work correctly with stdin
  - Provides proper filename context in all output formats
  - Improves editor integration capabilities

### Fixed

- **CLI**: Fixed `rumdl fmt -` to output original content when no issues found
  - Previously incorrectly output "No issues found in stdin" message
  - Now correctly outputs the original content unchanged
- **MD029**: Corrected list continuity detection and fix functionality
  - Improved handling of sublists and indented content
  - Better markdownlint compatibility

### Changed

- **Build**: Added mise version validation to pre-release checks
  - Prevents CI failures from non-existent mise versions

## [0.0.124](https://github.com/rvben/rumdl/compare/v0.0.123...v0.0.124) - 2025-08-22

### Added

- **Formatting**: Added stdin/stdout formatting support (closes #59)
  - `rumdl fmt` command for formatting markdown files (alias for `check --fix`)
  - `--stdin` with `--fix` now outputs formatted content to stdout
  - Support for `-` as stdin indicator (Unix convention: `rumdl fmt -`)
  - Clear separation between linting (diagnostics to stderr) and formatting (content to stdout)
  - Documentation updated with formatting examples

### Fixed

- **MD052**: Don't flag GitHub alerts as undefined references (closes #60)
  - GitHub alert syntax (`[!NOTE]`, `[!TIP]`, `[!WARNING]`, `[!IMPORTANT]`, `[!CAUTION]`) no longer flagged
  - Improved compatibility with GitHub-flavored markdown
- **MD009**: Fixed heading trailing space removal
  - Headings now have ALL trailing spaces removed (they serve no purpose in headings)
- **CLI**: Fixed stdin diagnostics output in check mode
  - Diagnostics now correctly output to stderr by default in check mode without `--fix`

## [0.0.123](https://github.com/rvben/rumdl/compare/v0.0.122...v0.0.123) - 2025-08-21

### Added

- **MD013**: Comprehensive markdown pattern preservation during text reflow
  - Preserves reference links, footnotes, math formulas, wiki links, and more
  - Centralized regex patterns for better maintainability

### Fixed

- **CLI**: Correct unfixable rules status display and fix counts (closes #56)
  - Rules marked as unfixable now show `[unfixable]` in yellow instead of `[fixed]`
  - Fix count now correctly excludes unfixable rules (e.g., "3 of 6" instead of "6 of 6")
  - Added FixCapability enum to Rule trait for compile-time safety
- **MD013**: Preserve reference links during text reflow
  - Reference-style links are now properly preserved when reflowing text
  - Fixed indicator display to correctly show `[fixed]` when issues are resolved
- **Tests**: Mark kramdown definition list doctest as text to fix test failures

### Changed

- **Internal**: Centralized markdown pattern regexes and extended reflow support
  - Improved code organization and reduced duplication
  - Better performance through shared regex compilation

## [0.0.122](https://github.com/rvben/rumdl/compare/v0.0.121...v0.0.122) - 2025-08-19

### Added

- **Configuration Discovery**: Automatic upward directory traversal to find configuration files (closes #58)
  - Searches parent directories for `.rumdl.toml`, `rumdl.toml`, or `pyproject.toml`
  - Similar behavior to `git`, `ruff`, and `eslint`
  - Stops at `.git` directory boundaries
- **--isolated flag**: New flag to disable all configuration discovery (Ruff-compatible)
  - Alias for `--no-config` for better ecosystem compatibility

## [0.0.121](https://github.com/rvben/rumdl/compare/v0.0.120...v0.0.121) - 2025-08-19

### Fixed

- **MD051**: Resolved remaining Issue #39 edge cases for link fragment validation
  - Fixed ampersand handling at boundaries: "& text" → "--text", "text &" → "text-"
  - Fixed cross-file link detection to properly ignore absolute paths (e.g., `/tags#anchor`)
  - Improved Liquid template handling to skip links with filters (e.g., `{{ url | relative_url }}`)
  - Fixed test expectations to match actual GitHub behavior for multiple spaces and trailing punctuation
  - Verified Jekyll/kramdown GFM underscore handling works correctly for technical identifiers

### Improved

- **MD051**: Enhanced anchor generation accuracy and security
  - Added comprehensive security hardening (Unicode normalization, RTL/LTR override prevention)
  - Improved emoji detection and boundary handling
  - Better performance with optimized regex patterns and early exit checks
  - Added regression tests for all Issue #39 scenarios

## [0.0.120](https://github.com/rvben/rumdl/compare/v0.0.119...v0.0.120) - 2025-08-16

### Performance

- Incremental improvements to various rule implementations

## [0.0.119](https://github.com/rvben/rumdl/compare/v0.0.118...v0.0.119) - 2025-08-15

### Fixed

- **MD051**: Fixed GitHub anchor generation algorithm to correctly handle consecutive spaces
  - "Test & Heading!" now correctly generates "test--heading" instead of "test-heading"
  - Improved compliance with GitHub's official anchor generation behavior
  - Fixed whitespace normalization bug that was collapsing multiple spaces to single spaces

### Improved

- **Code Quality**: Removed all `#[allow(dead_code)]` violations in codebase
  - Removed unused `InternalCodeBlockState` enum from document_structure.rs
  - Removed unused `extract_url_from_link` function from md057_existing_relative_links.rs
  - Removed unused `is_in_code_block` function from md007_ul_indent.rs

## [0.0.118](https://github.com/rvben/rumdl/compare/v0.0.117...v0.0.118) - 2025-08-14

### Performance

- Incremental improvements to various rule implementations

## [0.0.117](https://github.com/rvben/rumdl/compare/v0.0.116...v0.0.117) - 2025-08-14

### Fixed

- MD037: Fixed false positive with asterisks in inline code spans (issue #49)
  - Inline code content is now properly masked before emphasis detection
- MD011: Fixed false positive with array access patterns in link titles (issue #50)
  - Context detection now properly skips patterns inside code spans
- MD052: Fixed false positive with square brackets in HTML attributes (issue #51)
  - HTML tag detection prevents reference checking within HTML elements
- Added centralized skip context detection for improved accuracy across rules

## [0.0.116](https://github.com/rvben/rumdl/compare/v0.0.115...v0.0.116) - 2025-08-13

### Added

- Kramdown-style custom header IDs support (#44)
  - Headers can now have custom IDs using the `{#custom-id}` syntax
  - Custom IDs are preserved when fixing MD051 (link fragments)
  - MD026 (trailing punctuation) now ignores headers with custom IDs
  - Safe character validation: accepts Unicode letters/numbers, hyphens, underscores, and colons
  - Rejects problematic characters like spaces, quotes, brackets, and HTML/CSS special chars

### Fixed

- Pre-release script now correctly handles dynamic versioning in pyproject.toml
- Added Cargo.lock validation and `cargo publish --dry-run` checks to prevent release failures

## [0.0.115](https://github.com/rvben/rumdl/compare/v0.0.114...v0.0.115) - 2025-08-12

### Fixed

- Various bug fixes and improvements

## [0.0.114](https://github.com/rvben/rumdl/compare/v0.0.113...v0.0.114) - 2025-08-09

### Fixed

- Various bug fixes and improvements

## [0.0.113](https://github.com/rvben/rumdl/compare/v0.0.112...v0.0.113) - 2025-08-09

### Fixed

- Various bug fixes and improvements

## [0.0.112](https://github.com/rvben/rumdl/compare/v0.0.110...v0.0.112) - 2025-08-08

### Fixed

- Various bug fixes and improvements

## [0.0.110](https://github.com/rvben/rumdl/compare/v0.0.107...v0.0.110) - 2025-08-08

### Changed

- Various bug fixes and improvements

## [0.0.107](https://github.com/rvben/rumdl/compare/v0.0.106...v0.0.107) - 2025-08-06

### Fixed

- MD036: Remove automatic fix to prevent document corruption when bold/italic text is used as image captions, labels, or warnings (#23)
- MD011: No longer flags patterns like `()[1]` inside inline code as reversed links (#19)
- MD052: No longer flags reference patterns inside HTML comments as undefined references (#20)

## [0.0.106](https://github.com/rvben/rumdl/compare/v0.0.105...v0.0.106) - 2025-08-05

### Changed

- Moved benchmark binaries from Python package distribution
  - Benchmark tools are now in `benchmark/bin/` directory
  - Added `build-benchmarks` feature flag to explicitly build benchmarks
  - Python package now only includes the main `rumdl` binary
  - Significantly reduced installed package size

## [0.0.105](https://github.com/rvben/rumdl/compare/v0.0.104...v0.0.105) - 2025-08-05

### Fixed

- MD029: Fixed list continuation detection to properly handle variable marker widths (fixes #16)
  - List items with double-digit markers (e.g., "10. ") now correctly require 4+ spaces for continuation
  - List items with triple-digit markers (e.g., "100. ") now correctly require 5+ spaces for continuation
  - List items with any number of digits now correctly calculate required continuation indentation
- MD027: Improved tab handling and added bounds checking for range calculations
- Installation: Improved update experience for Cursor/Windsurf editors

### Added

- `--update` flag to check for newer versions and update if available
- Version checking with update notifications
- Marketplace-aware installation for VS Code forks
- Comprehensive tests for MD029 with large number markers (triple and quadruple digits)

### Changed

- Clarified `--force` flag behavior in help text

## [0.0.104](https://github.com/rvben/rumdl/compare/v0.0.102...v0.0.104) - 2025-08-02

### Added

- File-wide inline configuration support with `disable-file`, `enable-file`, and `configure-file` comments
- Support for JSON configuration within inline comments to customize rule behavior per file
- Enhanced inline configuration to handle edge cases with multiple comments on the same line
- Support for enabling specific rules when all rules are disabled

### Fixed

- Process inline configuration comments in order of appearance on the same line
- Skip processing inline configuration comments inside code blocks

## [0.0.102](https://github.com/rvben/rumdl/compare/v0.0.101...v0.0.102) - 2025-07-24

## [0.0.101](https://github.com/rvben/rumdl/compare/v0.0.100...v0.0.101) - 2025-07-23

## [0.0.100](https://github.com/rvben/rumdl/compare/v0.0.99...v0.0.100) - 2025-07-22

### Performance Improvements

- **MD032**: Eliminated redundant DocumentStructure creation through optimization interface delegation
  - Refactored check() method to delegate to check_with_structure() for shared parsing
  - Added fix_with_structure() helper method for optimized fixing operations
- **List Processing**: Major refactoring of complex list block merging logic for better maintainability
  - Extracted merge_adjacent_list_blocks into clean ListBlockMerger struct
  - Introduced BlockSpacing enum for clear categorization of list spacing types
  - Separated compatibility checking, spacing analysis, and merging logic into focused methods
- **Memory Management**: Added comprehensive performance stress tests for deeply nested lists
  - Created benchmarks for up to 20 levels of nesting with measurable performance baselines
  - Established performance thresholds: <3ms parsing, <4ms rule checking for extreme nesting
  - Added memory stress testing to prevent performance regressions

### Code Quality

- Improved separation of concerns in list processing logic
- Enhanced code maintainability through better structured algorithms
- Added comprehensive test coverage for pathological markdown structures

## [0.0.99](https://github.com/rvben/rumdl/compare/v0.0.98...v0.0.99) - 2025-07-22

### Fixed

- MD034: Added support for `ftps://` URLs
- MD034: Fixed detection of URLs in HTML comments (now properly ignored)
- MD039: Fixed escaped character handling in link text
- MD044: Fixed clippy warnings and improved pattern matching for proper names
- MD052: Enhanced nested bracket handling in reference links and images
- Fixed flaky performance tests by increasing timeout threshold for CI environments
- Improved test stability for Unicode list indentation tests

## [0.0.98](https://github.com/rvben/rumdl/compare/v0.0.97...v0.0.98) - 2025-07-18

### Added

- Homebrew tap support for easy installation on macOS and Linux
  - Created `homebrew-rumdl` tap repository
  - Added automatic archive creation for macOS builds in release workflow
  - Included SHA256 checksum generation for each platform
  - Set up automated formula updates on new releases
- Homebrew installation instructions in README

### Changed

- Enhanced release workflow to create platform-specific tar.gz archives
- Added repository dispatch to notify homebrew-rumdl on new releases

## [0.0.97](https://github.com/rvben/rumdl/compare/v0.0.96...v0.0.97) - 2025-07-17

### Changed

- Updated exit code handling for consistency:
  - Configuration errors now return exit code 2 (was 1)
  - File not found errors now return exit code 2 (was 1)
  - Invalid command arguments now return exit code 2 (was 1)
- Standardized exit codes across all error conditions:
  - Exit code 1: Reserved for linting issues found
  - Exit code 2: Tool errors (config parse errors, file not found, invalid arguments)

### Fixed

- Improved consistency in exit code handling across the entire codebase
- Updated all tests to expect correct exit codes for different error scenarios

## [0.0.96](https://github.com/rvben/rumdl/compare/v0.0.95...v0.0.96) - 2025-07-16

### Added

- MD013: Text reflow/wrapping functionality for automatic line breaking (fixes #13)
  - New `enable_reflow` configuration option (disabled by default)
  - Intelligently wraps long lines while preserving Markdown formatting
  - Preserves bold, italic, links, code spans, and other Markdown elements
  - Proper list continuation indentation that aligns with the text after markers
  - Preserves hard line breaks (two trailing spaces)
  - Does not wrap code blocks, tables, headings, or reference definitions
- Added `pulldown-cmark` dependency (v0.12.2) for improved Markdown parsing
- Comprehensive test coverage for text reflow functionality

### Changed

- MD013: Enhanced fix functionality with optional text reflow (opt-in feature)

### Fixed

- MD013: Fixed list indentation to properly align continuation lines with the text content

## [0.0.95](https://github.com/rvben/rumdl/compare/v0.0.94...v0.0.95) - 2025-07-15

### Added

- Implemented 3-tier exit code system following Ruff's convention:
  - Exit code 0: Success (no issues found)
  - Exit code 1: Linting violations found
  - Exit code 2: Tool error (config error, file access error, etc.)
- Added exit_codes module for cleaner exit code management

### Changed

- Updated all error handlers to use appropriate exit codes
- CI/CD systems can now distinguish between markdown issues (exit 1) and tool failures (exit 2)

### Documentation

- Updated README with exit code documentation
- Added exit codes section to CLI reference

## [0.0.94](https://github.com/rvben/rumdl/compare/v0.0.93...v0.0.94) - 2025-07-04

### Performance Improvements

- Implemented lazy code span loading - 3.8x speedup for 94% of rules that don't use code spans
- MD013: 34.5% faster check operations through aggressive early returns
- MD038: 14% faster by leveraging lazy code span loading
- MD044: 93.5% faster with global regex caching
- MD047: 8.3% faster using pre-computed line data
- MD053: 39.7% faster by leveraging pre-parsed reference definitions
- Overall LintContext creation improved by 11.7%

### Fixed

- MD053: Fixed escaped character handling in reference definitions

## [0.0.93](https://github.com/rvben/rumdl/compare/v0.0.92...v0.0.93) - 2025-07-03

## [0.0.92](https://github.com/rvben/rumdl/compare/v0.0.91...v0.0.92) - 2025-07-02

### Fixed

- MD036: Align with markdownlint behavior - emphasis ending with punctuation (e.g., `**Note:**`) is no longer flagged

## [0.0.91](https://github.com/rvben/rumdl/compare/v0.0.90...v0.0.91) - 2025-07-02

## [0.0.90](https://github.com/rvben/rumdl/compare/v0.0.89...v0.0.90) - 2025-07-01

## [0.0.89](https://github.com/rvben/rumdl/compare/v0.0.88...v0.0.89) - 2025-07-01

### Added

- Comprehensive unit test coverage for all 54 linting rules (~742 new tests)
- Unit tests for LSP server functionality
- Unit tests for all 11 output formatters
- Unit tests for Python bindings
- Test coverage improved from 75.4% to 77.1%

### Fixed

- MD005: Fixed blockquote handling to correctly ignore intentional separations
- MD054: Fixed overlapping match detection for link/image styles
- Strong style utility module refactored to remove unused code
- MD029: Fixed nested code block detection by implementing proper CommonMark fence closing rules
- MD052: Fixed false positives for arrays and references inside inline code spans
- MD013: Fixed line length calculation to intelligently handle URLs in non-strict mode

### Improved

- Test infrastructure now includes both unit and integration tests
- Better test organization with inline unit tests in implementation files

## [0.0.88](https://github.com/rvben/rumdl/compare/v0.0.87...v0.0.88) - 2025-06-28

### Added

- 11 new output formatters for enhanced compatibility:
  - `grouped` - Groups violations by file
  - `pylint` - Pylint-compatible format
  - `azure` - Azure Pipeline logging format
  - `concise` - Minimal file:line:col format
  - `github` - GitHub Actions annotation format
  - `gitlab` - GitLab Code Quality report format
  - `json` - Machine-readable JSON format
  - `json_lines` - JSONL format (one JSON object per line)
  - `junit` - JUnit XML format for CI integration
  - `sarif` - SARIF format for security tools
  - `text` - Default human-readable format with colors

### Changed

- **BREAKING**: Upgraded to Rust 2024 edition (requires Rust 1.87.0+)
- Improved code quality by fixing all 283 clippy warnings

### Fixed

- Config `output_format` field now properly merges from configuration files
- Pylint formatter now outputs correct `CMD` codes instead of generic `C` codes

### Optimized

- Removed unused dependencies (`glob`, `walkdir`)
- Reduced binary size with aggressive compilation flags (LTO, strip, opt-level=z)
- Improved performance through better regex compilation and caching

## [0.0.87](https://github.com/rvben/rumdl/compare/v0.0.86...v0.0.87) - 2025-06-16

## [0.0.86](https://github.com/rvben/rumdl/compare/v0.0.85...v0.0.86) - 2025-06-14

## [0.0.85](https://github.com/rvben/rumdl/compare/v0.0.84...v0.0.85) - 2025-06-11

## [0.0.84](https://github.com/rvben/rumdl/compare/v0.0.83...v0.0.84) - 2025-06-10

### Added

- Type-safe serde-based configuration system for all 24 configurable rules
- Dedicated config modules for each rule with compile-time validation
- Full IDE support with autocomplete for configuration options
- Centralized utilities for common parsing patterns

### Changed

- **BREAKING**: Internal configuration structure refactored (external API unchanged)
- Migrated all rules from manual TOML parsing to serde deserialization
- Improved performance through centralized parsing for:
  - Link and URL detection
  - Code span identification
  - List item processing
  - Block element detection
- Pre-computed line information for better performance
- ~40% reduction in configuration boilerplate code

### Fixed

- MD030: Correct handling of tab characters in list items

### Performance

- Significant performance improvements across multiple rules through:
  - Centralized regex compilation and caching
  - Reduced redundant parsing operations
  - More efficient text processing algorithms
  - Optimized pattern matching for MD044

## [0.0.83](https://github.com/rvben/rumdl/compare/v0.0.82...v0.0.83) - 2025-06-07

### Fixed

- Various bug fixes and performance improvements

## [0.0.82](https://github.com/rvben/rumdl/compare/v0.0.81...v0.0.82) - 2025-06-06

### Fixed

- Various bug fixes and stability improvements

## [0.0.81](https://github.com/rvben/rumdl/releases/tag/v0.0.81) - 2025-06-04

### Added

- Initial implementation of remaining rules for markdownlint parity
