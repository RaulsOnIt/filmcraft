//! Transcript search, selection and editing.

use craft::behavior::IconId;
use craft::behavior::fit::FitKeep;
use craft::keymap::CommandRef;
use craft::theme::variant::Tone;
use craft::ui::bars::{Bar, BarItem, BarItems, BarKind};
use craft::ui::contract::Politeness;
use craft::ui::contract::{Bind, Gap, Lazy, Pad, Props as _, Scroll, Show as _, ShowContainer as _};
use craft::ui::display::Progress;
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Stack;
use craft::ui::notices::{Notice, NoticeAction, NoticeIcon, NoticeLayout};
use craft::ui::primitives::IconSpec;
use craft::ui::runtime::env::Env as UiEnv;
use craft::ui::style::{Span, SurfaceKind, TypeRole};
use craft::ui::text::{RunWord, TextField, WordRange, WordRun, WordState};
use filmcraft_time::{TimeDisplay, format_time};
use serde_json::json;

use crate::FilmcraftApp;
use crate::dock::PanelKind;

/// Whether speech generation is available, including a held availability value.
pub(crate) fn filmcraft_speech_available(app: &FilmcraftApp) -> bool {
    app.holds.speech_available.unwrap_or_else(|| app.session.transcriber.is_some() || filmcraft_engine::transcript::speech_available())
}

/// The transcript selection (`app.ui.transcript_sel`), dropped once another sequence or document is shown: its word
/// indices are the sequence's it was made in, and would pick other words of another.
pub(crate) fn selection(app: &mut FilmcraftApp) -> Option<(usize, usize)> {
    let now = (app.session.document_epoch, app.session.state.active_sequence);
    if app.ui.transcript_sel_of.is_some_and(|of| of != now) {
        app.ui.transcript_sel = None;
    }
    app.ui.transcript_sel_of = Some(now);
    app.ui.transcript_sel
}

/// A transcription running in the background: what it is doing, how far it is, and Cancel. Automation ids:
/// `text.transcribing` (the notice; its label says what it is doing), `text.transcribing.progress`,
/// `text.transcribing.cancel`.
fn transcribing(app: &mut FilmcraftApp, ui: &mut egui::Ui, id: u64) {
    use std::sync::atomic::Ordering;
    let Some(job) = app.session.jobs.iter().find(|j| j.id == id) else { return };
    let (done, total) = (job.progress.done.load(Ordering::Relaxed), job.progress.total.load(Ordering::Relaxed));
    let status = match app.session.transcribe_jobs.iter().find(|pending| pending.job == id).and_then(|pending| pending.stage()) {
        None => tl!("Loading the speech model").to_owned(),
        Some((name, step)) if step == "reading the audio" => tlf!("Reading the audio of {name}", name),
        Some((name, step)) => {
            let action = match step.as_str() {
                "Analysing audio" => tl!("Analysing audio"),
                "Labelling speakers" => tl!("Labelling speakers"),
                "Done" => tl!("Done"),
                "Transcribing" => tl!("Transcribing"),
                other => other,
            };
            if let Some(percent) = step.strip_prefix("Transcribing ").and_then(|s| s.strip_suffix('%')) {
                tlf!("{name}: Transcribing {percent}%", name, percent)
            } else {
                tlf!("{name}: {action}", name, action)
            }
        }
    };
    let stopping = job.progress.cancel.load(Ordering::Relaxed);
    let fraction = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
    let shown = Notice::new(Tone::Neutral, status)
        .layout(NoticeLayout::Inline)
        .title(tl!("Transcribing…"))
        // what it is doing changes away from focus: screen readers hear it
        .announce(Politeness::Polite)
        .content(Progress::new(fraction).automation_key("text.transcribing.progress"), |_| {})
        .action(NoticeAction::new(if stopping { tl!("Stopping…") } else { tl!("Cancel") }).enabled(!stopping).part("cancel"))
        .automation_key("text.transcribing")
        .show(ui);
    if shown.action == Some(0) {
        super::run(app, ui, vec![("jobs.cancel".into(), json!({"job": id}))]);
    }
    // the progress moves without input: keep drawing while it runs
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
}

/// Shows the transcript and its editing actions.
pub(super) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let selected = selection(app);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("text-transcript"));
    if app.session.active_sequence().is_none() {
        crate::panels::empty_state(tl!("Open a sequence to see its transcript")).show(&mut child);
        return;
    }
    // A transcription running in the background, or Transcribe without the speech model asking to download it (G19):
    // the notice stands above the transcript, in place of the invitation to transcribe while there is none
    let running = filmcraft_engine::transcript::running_job(&app.session);
    if running.is_some() || app.ui.speech_download.is_some() {
        Stack::new().pad(Pad::Regular).fill_width().gap(Gap::Item).show(&mut child, |ui, _| {
            if let Some(id) = running {
                transcribing(app, ui, id);
            }
            crate::panels::speech_model::show(app, ui);
        });
        if app.transcript_cache.content(&app.session).words().is_empty() {
            return;
        }
    }
    let content = app.transcript_cache.content(&app.session);
    let words = content.words();
    if words.is_empty() {
        let note = if filmcraft_speech_available(app) {
            tl!("Speech-to-text turns the dialogue into editable text.")
        } else {
            tl!("This build has no speech-to-text; import a transcript with transcript.set.")
        };
        let notice = crate::panels::empty_state(note)
            .icon(NoticeIcon::Custom(IconSpec::svg(IconId::new("captions"))))
            .title(tl!("Transcribe sequence"))
            // the Transcribe Sequence dialog, so the language is chosen (auto-detect by default) before it runs
            .action(NoticeAction::command("sequence.transcribe").part("generate"))
            .automation_key("text.transcript");
        crate::panels::show_feature_empty_state(notice, &mut child);
        return;
    }
    let mut range = selected.filter(|(a, b)| *a < words.len() && *b < words.len()).map(|(anchor, end)| WordRange::new(anchor, end));
    let mut actions = Vec::new();
    let mut commit: Option<(usize, usize, String)> = None;
    let epoch = app.session.document_epoch;
    if app.ui.transcript_edit.as_ref().is_some_and(|e| e.epoch != epoch) {
        app.ui.transcript_edit = None;
    }
    let query = app.ui.transcript_search.trim().to_string();
    let literal = !query.is_empty() && !query.chars().any(char::is_whitespace);
    let matches: Vec<filmcraft_engine::transcript::TextMatch> = if literal {
        let find = &app.ui.transcript_find;
        filmcraft_engine::transcript::find_text(words.iter().map(|w| w.text.as_str()), &query, find.whole_word, find.match_case)
    } else {
        Vec::new()
    };
    if app.ui.transcript_find.current >= matches.len() {
        app.ui.transcript_find.current = 0;
    }
    Stack::new().fill().show(&mut child, |ui, _| {
        Bar::new(tl!("Transcript"), BarKind::Tool).show(ui, |ui, _| {
            // Select Find Box focuses the shown tab's search field by the Text panel's find key.
            let mut search = TextField::search(tl!("Search transcript"), Bind::bound(&mut app.ui.transcript_search))
                .placeholder(tl!("Search"))
                .automation_key("text.transcript.search");
            if let Some(key) = crate::panels::keyboard::find_key(PanelKind::Text) {
                search = search.doc_key(key);
            }
            search.show(ui);
            let params = range.as_ref().map_or_else(|| json!({}), |r| json!({"from": r.first(), "to": r.last()}));
            let items = [
                ("extract", "transcript.extract", true),
                ("lift", "transcript.lift", true),
                ("removeFillers", "transcript.removeFillers", false),
                ("removePauses", "transcript.removePauses", false),
                ("createCaptions", "transcript.createCaptions", false),
                ("export", "transcript.export", false),
            ]
            .into_iter()
            .map(|(part, command, needs_range)| {
                let command = CommandRef::with_params(command, if needs_range { params.clone() } else { json!({}) });
                // The selection actions stay on the strip beside the search field; the rest may move into "More".
                let keep = if needs_range { FitKeep::Pinned } else { FitKeep::Free };
                BarItem::new(command).keep(keep).automation_key(format!("text.transcript.{part}")).enabled(!needs_range || range.is_some())
            })
            .collect();
            BarItems::new(items).show(ui);
        });
        // Find and Replace have their own rows, which wrap, so a narrow panel never hides their buttons
        Bar::new(tl!("Find"), BarKind::Options).wrap().show(ui, |ui, _| find_controls(app, ui, &matches));
        if app.ui.transcript_find.replace_open && !matches.is_empty() {
            replace_row(app, ui, &matches);
        }
        // a single-word query is a literal Find (punctuation and all, as Replace uses it); a phrase keeps the word search
        let highlights = if literal {
            let mut flags = vec![false; words.len()];
            for m in matches.iter() {
                if let Some(f) = flags.get_mut(m.word) {
                    *f = true;
                }
            }
            std::sync::Arc::new(flags)
        } else {
            app.transcript_cache.highlights(&app.ui.transcript_search)
        };
        let current = content.word_at(app.session.playhead());
        let rate = app.session.sequence_rate();
        let df = app.session.active_sequence().is_some_and(|seq| seq.settings.drop_frame);
        // The words sit in a sunken well under the toolbar, as production set them apart from the panel.
        Stack::new().fill().surface(SurfaceKind::Sunken).pad(Pad::Control).gap(Gap::Item).scroll(Scroll::vertical()).show(ui, |ui, _| {
            // A paragraph out of view does not run: it keeps the size of its last run, and a paragraph never shown takes
            // an upper estimate from its type roles' line heights and its word count.
            let (heading_line, body_line, body_size) = {
                let type_env = UiEnv::of(ui);
                let type_tokens = &type_env.tokens.typography;
                (type_tokens.get(TypeRole::Caption).line_height, type_tokens.get(TypeRole::Body).line_height, type_tokens.get(TypeRole::Body).size)
            };
            for (pi, paragraph) in content.paragraphs.iter().enumerate() {
                let characters: usize = paragraph.clone().map(|i| words[i].text.chars().count() + 1).sum();
                let lines = (characters as f32 * body_size / ui.available_width().max(body_size)).ceil().max(1.0);
                Lazy::new(pi, heading_line + lines * body_line).show(ui, |ui| {
                    let first = &words[paragraph.start];
                    let heading = format!(
                        "{}  {}",
                        first.speaker.as_deref().unwrap_or(tl!("Speaker")),
                        format_time(first.start, rate, df, TimeDisplay::Timecode, 48_000)
                    );
                    // The speaker line reads muted, not bold, as production drew it.
                    Text::styled(vec![Span::new(heading)])
                        .role(TypeRole::Caption)
                        .shade(Shade::Muted)
                        .automation_key(format!("text.transcript.paragraph.{pi}.heading"))
                        .show(ui);
                    let run: Vec<_> = paragraph
                        .clone()
                        .map(|i| RunWord {
                            key: i,
                            text: words[i].text.clone(),
                            state: if highlights.get(i).copied().unwrap_or(false) { WordState::Match } else { WordState::Normal },
                        })
                        .collect();
                    // a double-clicked paragraph is edited as text in place: typing, punctuation, copy and paste;
                    // Enter or clicking away applies it, Escape leaves it as it was
                    if let Some(edit) = app.ui.transcript_edit.as_mut().filter(|e| e.paragraph == pi) {
                        let take = std::mem::take(&mut edit.focus);
                        let mut field = TextField::new(tl!("Transcript paragraph"), Bind::bound(&mut edit.draft))
                            .wraps()
                            .submits()
                            .submit_key(craft::ui::primitives::SubmitKey::Enter)
                            .automation_key(format!("text.transcript.paragraph.{pi}.edit"));
                        if take {
                            // the opened editor takes the focus in the pass it opens, caret ready for typing
                            field = field.request_focus(craft::ui::runtime::focus::FocusRequest::Take);
                        }
                        let field = field.show(ui);
                        use craft::behavior::EditEvent;
                        // Escape ends the field's typing without a commit (a Cancel), or reaches us when it had none
                        let escaped = field.events.iter().any(|e| matches!(e, EditEvent::Cancel { .. })) || ui.input(|i| i.key_pressed(egui::Key::Escape));
                        let committed = field.events.iter().any(|e| matches!(e, EditEvent::Commit { .. } | EditEvent::Set { .. }));
                        let done = committed || field.response.lost_focus();
                        if escaped && !committed {
                            app.ui.transcript_edit = None;
                        } else if done {
                            commit = Some((edit.from, edit.to, edit.draft.clone()));
                            app.ui.transcript_edit = None;
                        }
                        return;
                    }
                    let out = WordRun::new(tl!("Transcript words"), &run, Bind::bound(&mut range))
                        .current(current)
                        .automation_key(format!("text.transcript.paragraph.{pi}"))
                        // production's word keys, by the word's place in the whole transcript
                        .word_keys("text.transcript.word")
                        .show(ui);
                    // the words take the clicks themselves: two clicks on the run within half a second are a double-click
                    let rect = out.edit.response.rect;
                    let (clicked, now) = ui.input(|i| (i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p)), i.time));
                    let last_click = egui::Id::unique("text.transcript.lastClick");
                    let double = clicked && ui.data(|d| d.get_temp::<(usize, f64)>(last_click)).is_some_and(|(p, t)| p == pi && now - t <= 0.5);
                    if clicked {
                        // a double-click starts a new pair
                        ui.data_mut(|d| {
                            if double {
                                d.remove::<(usize, f64)>(last_click);
                            } else {
                                d.insert_temp(last_click, (pi, now));
                            }
                        });
                    }
                    if double && !paragraph.is_empty() {
                        let text = paragraph.clone().map(|i| words[i].text.as_str()).collect::<Vec<_>>().join(" ");
                        app.ui.transcript_edit =
                            Some(crate::state::TranscriptEdit { paragraph: pi, from: paragraph.start, to: paragraph.end - 1, draft: text, epoch, focus: true });
                    }
                    match out.edit.value() {
                        Some(Some(picked)) => {
                            app.ui.transcript_sel = Some((picked.anchor, picked.end));
                            actions.push(("transcript.select".into(), json!({"from": picked.first(), "to": picked.last()})));
                        }
                        // The run cleared its range (a click off the words, or Escape): Extract and Lift go with it.
                        Some(None) => app.ui.transcript_sel = None,
                        None => {}
                    }
                });
            }
        });
    });
    if let Some((from, to, text)) = commit {
        actions.push(("transcript.editWords".into(), json!({"from": from, "to": to, "text": text})));
        // word indices after the edit are not the selected ones any more
        app.ui.transcript_sel = None;
    }
    super::run(app, ui, actions);
}

/// Find's Search Settings, the match count with previous and next, and the Replace switch.
fn find_controls(app: &mut FilmcraftApp, ui: &mut egui::Ui, matches: &[filmcraft_engine::transcript::TextMatch]) {
    use craft::ui::buttons::Button;
    use craft::ui::contract::Trigger;
    use craft::ui::menu::{Menu, MenuItem};

    let opener =
        Button::new(tl!("Search Settings…")).tooltip(tl!("Whole word and capitalization for Find")).automation_key("text.transcript.find.settings").show(ui);
    Menu::new(tl!("Search settings")).opened_by(&opener.response, Trigger::Click).show(ui, |ui, _| {
        let find = &mut app.ui.transcript_find;
        if MenuItem::new(tl!("Search whole single word")).check(find.whole_word).automation_key("text.transcript.find.wholeWord").show(ui).ran {
            find.whole_word = !find.whole_word;
        }
        if MenuItem::new(tl!("Match capitalization")).check(find.match_case).automation_key("text.transcript.find.matchCase").show(ui).ran {
            find.match_case = !find.match_case;
        }
    });
    if app.ui.transcript_search.trim().is_empty() {
        return;
    }
    let n = matches.len();
    let count = if n == 0 {
        tl!("No results").to_string()
    } else {
        let i = app.ui.transcript_find.current + 1;
        tlf!("{i} of {n}", i, n)
    };
    Text::new(count).shade(Shade::Muted).automation_key("text.transcript.find.count").show(ui);
    let step = |app: &mut FilmcraftApp, forward: bool| {
        let find = &mut app.ui.transcript_find;
        find.current = if forward { (find.current + 1) % n } else { (find.current + n - 1) % n };
        // the current match's word is selected, so it shows in the words and the timeline actions can use it
        let w = matches[app.ui.transcript_find.current].word;
        app.ui.transcript_sel = Some((w, w));
    };
    if Button::new(tl!("Previous")).enabled(n > 0).automation_key("text.transcript.find.previous").show(ui).clicked() {
        step(app, false);
    }
    if Button::new(tl!("Next")).enabled(n > 0).automation_key("text.transcript.find.next").show(ui).clicked() {
        step(app, true);
    }
    if Button::new(tl!("Replace…"))
        .tooltip(tl!("Replace the found text; leave Replace with empty to delete it"))
        .enabled(n > 0)
        .automation_key("text.transcript.find.replaceToggle")
        .show(ui)
        .clicked()
    {
        app.ui.transcript_find.replace_open = !app.ui.transcript_find.replace_open;
    }
}

/// The Replace row: Replace with (empty deletes), Replace (the current match) and Replace All (every match, one undo
/// step). The words' text changes; clips, timing and captions do not.
fn replace_row(app: &mut FilmcraftApp, ui: &mut egui::Ui, matches: &[filmcraft_engine::transcript::TextMatch]) {
    use craft::ui::buttons::Button;
    let mut run: Option<Option<usize>> = None;
    Bar::new(tl!("Replace"), BarKind::Options).wrap().show(ui, |ui, _| {
        TextField::new(tl!("Replace with"), Bind::bound(&mut app.ui.transcript_find.replace_with))
            .placeholder(tl!("Replace with (empty deletes)"))
            .automation_key("text.transcript.find.with")
            .show(ui);
        if Button::new(tl!("Replace")).enabled(!matches.is_empty()).automation_key("text.transcript.find.replace").show(ui).clicked() {
            run = Some(Some(app.ui.transcript_find.current));
        }
        if Button::new(tl!("Replace All")).enabled(!matches.is_empty()).automation_key("text.transcript.find.replaceAll").show(ui).clicked() {
            run = Some(None);
        }
    });
    let Some(which) = run else { return };
    let find = app.ui.transcript_find.clone();
    let mut params = json!({
        "query": app.ui.transcript_search.trim(), "with": find.replace_with,
        "wholeWord": find.whole_word, "matchCase": find.match_case,
    });
    if let Some(m) = which {
        params["match"] = json!(m);
    }
    match app.session.execute("transcript.replace", params) {
        Ok(r) => {
            let remaining = r["remaining"].as_u64().unwrap_or(0);
            // Replace All closes the row; Replace keeps it while matches remain
            if which.is_none() || remaining == 0 {
                app.ui.transcript_find.replace_open = false;
            }
            app.ui.transcript_sel = None;
            let n = r["replaced"].as_u64().unwrap_or(0);
            app.ui.status = tlf!("Replaced {n} match(es) in the transcript", n);
        }
        Err(e) => app.ui.status = e.to_string(),
    }
}
