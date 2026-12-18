# Robis's FilmCraft fork — handoff to Claude Code

Read this first, then `AGENTS.md` (the repository rules). Robis writes in English or Latvian; answer in his language. He wants honest, critical advice, not agreement, and short answers.

## Where things are

- **Fork:** `RaulsOnIt/filmcraft`, branch **`robis/captions`** (upstream `storytold/filmcraft`, branched at `ac3af8b`). All work is on this branch; commit subjects start with an `R<n>:` task id. Never push to upstream or open PRs there without asking.
- **Windows build in CI:** `.github/workflows/robis-windows-build.yml` builds `filmcraft` + `filmcraft-cli` (release, `--features filmcraft/neural-voices`) on every push to `robis/**` and uploads the artifact `FilmCraft-robis-windows-x64` (about 25–30 min). With Claude Code on the PC this is no longer needed for testing: build locally.
- **Build and run locally (Windows):** install Rust (rustup, MSVC toolchain). Then `cargo run -p filmcraft --release` (first build is long; later ones are quick), or `cargo run -p filmcraft -- --control 9886` for the control channel. Checks per AGENTS.md: `cargo fmt --check`, `cargo clippy -p <crate> --all-targets -- -D warnings`, `cargo nextest run -p <crate>` (or `cargo test -p <crate>`). UI tests: `cargo test -p filmcraft-ui-egui --test it -- <filter>`.
- **Mac build in CI:** `.github/workflows/robis-macos-build.yml` builds an Apple Silicon `FilmCraft.app` in a DMG with `packaging/macos/package.sh` (ad-hoc signed, not notarized: first launch needs right-click ▸ Open, or `xattr -dr com.apple.quarantine /Applications/FilmCraft.app`). Artifact `FilmCraft-robis-macos-arm64`.
- **Build and run locally (Mac):** `xcode-select --install`, then rustup (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`), then `cargo run -p filmcraft --release` in the clone.
- **Robis's PC tools (outside the repo):** `C:\Users\robis\Downloads\yt dlp\FilmCraft tools\captions_panel.py` (+ `Captions panel.bat`), a Python/tkinter add-on from before the built-in features: ElevenLabs Scribe transcription, style presets, `.prtextstyle` import, stacked animation rows. The ElevenLabs key is in the env var `ELEVENLABS_API_KEY`: use it, never print it. Mostly superseded by the built-in features below.

## What the branch adds (R0–R19)

| Id | What |
|---|---|
| R0 | Windows build workflow (separate commit, as AGENTS.md wants) |
| R1 | Create Captions asks for rules: max characters (default 16), single/double lines, min/max seconds (0.3/1.6), gap frames |
| R2, R3, R7 | Sharp outlines: vector stroker with miter/round/bevel joins + miter limit (`crates/text/src/stroke.rs`); graphics and captions use it |
| R4, R19 | An effect, preset, Lumetri preset or **transition** dropped on one of several selected clips goes on all of them (Timeline and Effect Controls), one undo step (`effects.applyTransitionToClips`) |
| R5 | Properties shows a one-layer graphic's layer without picking it, so multi-clip edits work for upgraded captions |
| R6, R10 | Premiere `.prtextstyle` import (font, font style, size only) as caption style presets; Effects ▸ Import Presets routes `.prtextstyle` there |
| R8, R12 | Transcript paragraphs edited in place (double-click, Enter applies, Escape cancels); `transcript.editWords` aligns old/new words with an LCS diff so unchanged words keep their time |
| R9 | A selected caption shows its track style in Properties |
| R11 | Upgrade Caption to Graphic keeps outline corners |
| R13 | Tests: vertical mouse wheel scrolling (works; Edit ▸ Preferences ▸ Timeline ▸ Timeline Mouse Scrolling) |
| R14 | Caption style presets export/import as FilmCraft `.fcstyle` (all fields; **not** a Premiere file) |
| R15 | Transcript Find & Replace: literal, punctuation-aware, whole word / match case, Replace / Replace All (one undo step) |
| R16 | Captions get a graphic's text options (caps, faux bold/italic, underline, strikethrough, tracking, outline type, box padding/radius, drop shadow) and are **drawn by the graphic text renderer** via `render::caption_graphic::caption_layer`, the same layer Upgrade Caption to Graphic places |
| R17 | Italian speech transcribed in Italian: "auto" language now reaches the engine; Transcribe button opens the language dialog; auto-detect on by default |
| R18 | Transcript tab refreshes on every edit (cache keyed on `session.revision`) |

## Open items

1. **Shake still lands on one caption** (Robis, 17 Dec). Not yet known whether "shake" is the Camera Shake video effect, the Earthquake transition, one of his own presets (e.g. REHON+TEXT), or his Python panel's animation rows; also "ds" is unexplained. Ask him to show it, reproduce, then fix that path.
2. **Premiere `.prtextstyle` colours/stroke/caps** are not decoded. The `.mogrt` work below decodes the same text-style FlatBuffer; reuse it to finish `crates/engine/src/prtextstyle.rs`. A real `.prtextstyle` **writer** (Premiere-compatible export) needs that too and must be proven to open in Premiere.
3. **Style libraries** (project vs local styles, style browser, Track Style "+" Create/Import) are not built.
4. **Upgrade Caption to Graphic** removes the captions without warning (Undo restores).

## Next task: import Adobe Motion Graphics Templates (`.mogrt`), first target Robis's **Fusbal+**

Robis's spec is the authority (he has `FilmCraft-Adobe-MOGRT-and-Fusbal-Import-Spec.md`; ask him for it and for the `.mogrt`). The goal: add a graphics template to FilmCraft **without losing position, style and look**, as live editable text, not an image.

**Scope:** only Premiere-native templates (`project.prgraphic`); refuse After Effects ones (`project.aegraphic`) with a clear message. Import via Essential Graphics ▸ Browse ▸ Import (accept `.fcgt` and `.mogrt`), convert to a FilmCraft `.fcgt` user template, never half-import, never run anything from the package, never ship Adobe files or fonts. Reader belongs with the other Premiere readers (`crates/engine/src/prfpset.rs`, `prtextstyle.rs`); AGENTS.md rule 9 prefers craft-libs, but this fork does not publish there: note the departure in the commit.

**Package layout (checked on Robis's `Fusbal+.mogrt`):**
- `.mogrt` = ZIP: `definition.json`, `project.prgraphic`, `thumb.png`, `thumb.mp4`.
- `definition.json`: `capsuleName` "Fusbal+"; one client control: `type: 6` (text), `uiName` "TextLayer", `value` "fusbal+", `id` "4"; `sourceInfoLocalized.en_US`: `framesize` 1080×1920, `framerate.ticksperframe` 4233600000 (= 60 fps in FilmCraft's 254 016 000 000 ticks/s), `duration` {scale 15, value 667} = 44.47 s for this export (the spec's 1.8 s was another export; read it, don't hardcode).
- `project.prgraphic` = ZIP holding one `.prproj` (here `MrBeastJelly.prproj`), gzip-compressed XML.
- In the XML: one `AE.ADBE Graphic Group` with `AE.ADBE Text`, `AE.ADBE Opacity`, `AE.ADBE Geometry2`. Text source is an `ArbVideoComponentParam` "Source Text" whose `<StartKeyframeValue Encoding="base64">` is a 12-byte header (u32 length, u32 0, magic `44 33 22 11`) + FlatBuffer (736 bytes here), the same format as `.prtextstyle`.
- Points are fractions of the frame (`0.5:0.5`); keyframes are `<Keyframes>time,value,interp,…;` with Premiere's tick times.

**Ground truth from Robis's Premiere screenshots (17 Dec):**
- Text layer "fusbal+": runs **"fus"** and **"+"** in **SF Distant Galaxy** (`SFDistantGalaxy`) Regular **30**, fill **white**; **"bal"** in **Showcard Gothic** (`ShowcardGothic-Reg`) **50**, fill **#F30404**, with faux bold, faux italic and all caps on.
- Shared: tracking **10**, kerning 0, leading **14**, baseline-ish value **155** (fus/+) / **147** (bal) (the icon after leading; confirm which field), tab width **474**, tsume **98**; centre aligned.
- Stroke off (4 px white Outer defined but unchecked), background off.
- Shadow **on**: opacity **30**, angle **135°**, distance **3**, size **6**, blur **12**.
- Position **135, 850.7**, anchor 0,0, scale 100%, rotation 0, **opacity 60%** on all.
- **Drop the Scale Height bounce animation** (84 → 87 → 80 → 100%): Robis saved it by accident and always removes it. The importer should still read keyframes in general, but this template's result should have none.

**FlatBuffer offsets found so far (in the 736-byte payload after the 12-byte header, floats LE):** size 30 @172, tab 474 @184, leading 14 @188; for the "bal" run: 147 @396, tracking 10 @404, size 50 @416; for the other runs: 155 @536 and @696, tracking 10 @544/@704, size 30 @556/@712. Strings: `ShowcardGothic-Reg` @244, `SFDistantGalaxy` @268, `bal` @460, `fus` @620 ("+" is a one-character string not caught by the scan). Walk the FlatBuffer tables properly (vtables) rather than relying on offsets; colours (white, #F30404 ≈ 0.953/0.016/0.016) and the faux/caps flags are still to be located. Robis can export variants from Premiere (one change each) to pin fields down.

**FilmCraft side:** `.fcgt` templates already have text layers, per-character style runs (`LayerExtra.runs`, `apply_char_style`), controls bound to params, keyframes, shadow and caps (see `crates/engine/src/graphic_templates.rs`, `crates/project/src/graphic*.rs`). Build the template from parsed data, bind control "TextLayer" to the text layer's `text` parameter, keep the transparent background. Add a second native `.mogrt` test case so it is a real importer, not a fusbal special case. Fixtures must be our own (AGENTS.md rules 23–24): do not commit Robis's `.mogrt`; make a synthetic one in tests.

## Ways of working Robis expects

- Layer changes on top; never rebuild from scratch. One task id per commit; workflow changes in their own commit.
- Clean room (AGENTS.md rule 23): learn from Robis's own files and his descriptions/screenshots of Premiere; don't read Adobe code or GPL sources, and don't drive Premiere yourself.
- Don't weaken tests; when a behaviour changes on purpose, change the test and say why in the commit.
- Tell him plainly what isn't done or isn't verified.
