//! One dialog for everything that is asked as a path, for JSON, YAML and XML: query, go to and
//! "path = value". The language of the active tab decides how the path is read.

use super::*;
use crate::core::{jsonedit, jsontools, xmledit, xmltools, yamltools};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathMode {
    Query,
    GoTo,
    Set,
}

/// Split `path = value` at the first `=` that is not inside `[...]` or quotes.
fn split_assignment(text: &str) -> Option<(&str, &str)> {
    let (mut depth, mut quote) = (0i32, None);
    for (i, c) in text.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '[' => depth += 1,
                ']' => depth -= 1,
                '=' if depth <= 0 => return Some((text[..i].trim(), text[i + 1..].trim())),
                _ => {}
            },
        }
    }
    None
}

#[derive(Clone, Copy)]
enum Lang {
    Json,
    Yaml,
    Xml,
}

impl App {
    fn path_lang(&self) -> Lang {
        if self.active_is_yaml() {
            Lang::Yaml
        } else if self.active_is_xml() {
            Lang::Xml
        } else {
            Lang::Json
        }
    }

    /// Open the dialog, filled in with the path (and value) at the cursor.
    pub(super) fn path_dialog_open(&mut self, mode: PathMode) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let e = &t.view.editor;
        let (text, row) = (e.text(), e.line_of(e.sel.head));
        let at = text.char_indices().nth(e.sel.head).map_or(text.len(), |(i, _)| i);
        let lang = self.path_lang();
        let path = match lang {
            Lang::Yaml => yamltools::path_at(&text, row),
            Lang::Xml => xmltools::path_at(&text, at).unwrap_or_default(),
            Lang::Json => jsontools::path_at(&text, at).unwrap_or_default(),
        };
        let start = match (mode, lang) {
            (PathMode::Query, Lang::Json) => "$".into(),
            (PathMode::Query, Lang::Xml) => "//".into(),
            (PathMode::Query, Lang::Yaml) => String::new(),
            (PathMode::GoTo, _) => path,
            (PathMode::Set, _) if path.is_empty() => String::new(),
            (PathMode::Set, _) => {
                let value = match lang {
                    Lang::Yaml => yamltools::value_at(&text, &path).unwrap_or_default(),
                    Lang::Xml => xmledit::query(&text, &path).ok().and_then(|_| xmledit::read(&text).ok().and_then(|d| (0..d.elems.len()).find(|&i| d.path(i) == path).filter(|&i| d.elems[i].children.is_empty()).map(|i| d.elems[i].text.clone()))).unwrap_or_default(),
                    Lang::Json => jsontools::query(&text, &path).ok().map(|r| r.0).filter(|v| !v.contains('\n')).unwrap_or_default(),
                };
                format!("{path} = {value}")
            }
        };
        self.dialog = Some(Dialog::Path { mode, text: start, error: None, fresh: true });
    }

    pub(super) fn path_dialog(&mut self, ctx: &egui::Context, mode: PathMode, mut text: String, mut error: Option<String>, fresh: bool) {
        let lang = self.path_lang();
        let (title, hint) = match mode {
            PathMode::Query => ("Query by Path", match lang {
                Lang::Json => "Examples: $.items[0].name    items[*].id    ..price",
                Lang::Yaml => "Examples: spec.containers[0].image    items[*].name    ..image",
                Lang::Xml => "Examples: /catalog/book[2]/title    //price    //book[@id='b1']/@lang",
            }),
            PathMode::GoTo => ("Go to Path", match lang {
                Lang::Xml => "Path, for example: /catalog/book[2]/title",
                _ => "Path, for example: spec.containers[0].image",
            }),
            PathMode::Set => ("Set Value at Path", match lang {
                Lang::Xml => "Path = value, for example: /server/port = 8080  or  //book[@id='b1']/@lang = de",
                _ => "Path = value, for example: spec.replicas = 5",
            }),
        };
        let (mut ok, mut cancel) = (false, false);
        egui::Window::new(title).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.label(hint);
            let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(420.0));
            if fresh {
                r.request_focus();
            }
            if mode == PathMode::Set {
                ui.label(egui::RichText::new("Changes one value, or adds it under its parent. Comments and the rest of the file stay as they are.").weak().small());
            }
            if let Some(e) = &error {
                ui.colored_label(egui::Color32::from_rgb(220, 90, 90), e);
            }
            ui.horizontal(|ui| {
                ok = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if ok {
            match self.run_path(mode, lang, &text) {
                Ok(()) => {
                    self.dialog = None;
                    return;
                }
                Err(why) => error = Some(why),
            }
        }
        if cancel {
            self.dialog = None;
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.view.want_focus = true;
            }
        } else {
            self.dialog = Some(Dialog::Path { mode, text, error, fresh: false });
        }
    }

    fn run_path(&mut self, mode: PathMode, lang: Lang, text: &str) -> Result<(), String> {
        let doc = self.tabs.get(self.active).map(|t| t.view.editor.text()).unwrap_or_default();
        let chars = |byte: usize| doc[..byte].chars().count();
        match mode {
            PathMode::Query => {
                let ((result, count), language) = match lang {
                    Lang::Yaml => (yamltools::query(&doc, text)?, "YAML"),
                    Lang::Xml => (xmledit::query(&doc, text)?, "XML"),
                    Lang::Json => (jsontools::query(&doc, text).map_err(|e| {
                        if text.trim().is_empty() || e.at == 0 {
                            return e.what.to_owned();
                        }
                        let (line, col) = e.line_col(&doc);
                        format!("The document: line {line}, column {col}: {}", e.what)
                    })?, "JSON"),
                };
                if count == 0 {
                    return Err("Nothing matches this path".into());
                }
                self.open_result(&result, language);
                self.say(if count == 1 { "1 match".into() } else { format!("{count} matches") });
            }
            PathMode::GoTo => {
                let at = match lang {
                    Lang::Yaml => {
                        let row = yamltools::row_of(&doc, text)?;
                        let e = &self.tabs[self.active].view.editor;
                        e.line_start(row.min(e.line_count() - 1))
                    }
                    Lang::Xml => chars(xmledit::locate(&doc, text)?),
                    Lang::Json => chars(jsonedit::locate(&doc, text)?),
                };
                self.go_to_char(at);
            }
            PathMode::Set => {
                let (path, value) = split_assignment(text).ok_or("Write the path, then =, then the value")?;
                let new = match lang {
                    Lang::Yaml => yamltools::set_at(&doc, path, value)?,
                    Lang::Xml => xmledit::set_at(&doc, path, value)?,
                    Lang::Json => jsonedit::set_at(&doc, path, value)?,
                };
                self.replace_all(new);
                self.say(format!("Set {path} = {value}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::split_assignment;

    #[test]
    fn the_first_equals_outside_brackets_ends_the_path() {
        assert_eq!(split_assignment("a.b = x=y"), Some(("a.b", "x=y")));
        assert_eq!(split_assignment("//b[@id='1=2']/@k=v"), Some(("//b[@id='1=2']/@k", "v")));
        assert_eq!(split_assignment("$[\"a=b\"] = 1"), Some(("$[\"a=b\"]", "1")));
        assert_eq!(split_assignment("a.b"), None);
    }
}
