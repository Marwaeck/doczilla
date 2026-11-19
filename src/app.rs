//! The DocZilla window: sidebar, search, result list, details and search places.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use eframe::egui::{
    self, text::LayoutJob, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout,
    Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, TextFormat, Vec2,
};

use crate::indexer::{self, Job, JobKind};
use crate::model::{DocEntry, IndexFile, Kind, Location, MailEntry, Settings, Store};
use crate::search;
use crate::theme::{self, *};
use crate::util::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Docs(Option<Kind>),
    Mails,
    Places,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Relevance,
    Newest,
    Name,
    Largest,
}


pub struct DocApp {
    store: Store,
    settings: Settings,
    docs: Arc<Vec<DocEntry>>,
    mails: Arc<Vec<MailEntry>>,
    kind_counts: HashMap<Kind, usize>,
    last_indexed: i64,
    errors: Vec<String>,
    mail_denied: Vec<String>,
    job: Option<Job>,
    view: View,
    query: String,
    mail_query: String,
    names_only: bool,
    sort: Sort,
    loc_filter: Option<String>,
    mail_src_filter: Option<String>,
    mail_with_att: bool,
    doc_results: Vec<usize>,
    mail_results: Vec<usize>,
    dirty: bool,
    last_edit: f64,
    sel_doc: Option<usize>,
    sel_mail: Option<usize>,
    settings_changed: bool,
    index_after_load: bool,
    shot: Option<PathBuf>,
    frames: u32,
    shot_sent: bool,
    logo: egui::TextureHandle,
}

impl DocApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        store: Store,
        shot: Option<PathBuf>,
        index_now: bool,
        start_query: Option<String>,
        start_mails: bool,
    ) -> Self {
        theme::apply(&cc.egui_ctx);
        let settings = store.load_settings();
        let logo = cc.egui_ctx.load_texture(
            "doczilla-logo",
            egui::ColorImage::from_rgba_unmultiplied([192, 192], &theme::icon_rgba(192)),
            egui::TextureOptions::LINEAR,
        );
        let job = Some(indexer::spawn_load(store.clone(), cc.egui_ctx.clone()));
        DocApp {
            store,
            settings,
            docs: Arc::new(Vec::new()),
            mails: Arc::new(Vec::new()),
            kind_counts: HashMap::new(),
            last_indexed: 0,
            errors: Vec::new(),
            mail_denied: Vec::new(),
            job,
            view: if start_mails { View::Mails } else { View::Docs(None) },
            query: if start_mails { String::new() } else { start_query.clone().unwrap_or_default() },
            mail_query: if start_mails { start_query.unwrap_or_default() } else { String::new() },
            names_only: false,
            sort: Sort::Relevance,
            loc_filter: None,
            mail_src_filter: None,
            mail_with_att: false,
            doc_results: Vec::new(),
            mail_results: Vec::new(),
            dirty: true,
            last_edit: f64::NEG_INFINITY,
            sel_doc: None,
            sel_mail: None,
            settings_changed: false,
            index_after_load: index_now,
            shot,
            frames: 0,
            shot_sent: false,
            logo,
        }
    }

    // ------------------------------------------------------------ data

    fn apply_index(&mut self, idx: IndexFile) {
        self.kind_counts.clear();
        for d in &idx.docs {
            *self.kind_counts.entry(d.kind).or_default() += 1;
        }
        self.last_indexed = idx.finished;
        self.errors = idx.errors;
        self.mail_denied = idx.mail_denied;
        self.docs = Arc::new(idx.docs);
        self.mails = Arc::new(idx.mails);
        self.sel_doc = None;
        self.sel_mail = None;
        self.dirty = true;
        self.last_edit = f64::NEG_INFINITY;
    }

    fn start_index(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        self.settings_changed = false;
        self.job = Some(indexer::spawn_index(
            self.settings.clone(),
            self.docs.clone(),
            self.mails.clone(),
            self.store.clone(),
            ctx.clone(),
        ));
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        let mut g = job.progress.lock().unwrap();
        if !g.finished {
            drop(g);
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
            return;
        }
        let done = g.done.take();
        drop(g);
        let kind = job.kind;
        self.job = None;
        if let Some(idx) = done {
            self.apply_index(idx);
        }
        if kind == JobKind::Load && self.index_after_load {
            self.index_after_load = false;
            self.start_index(ctx);
        }
    }

    fn save_settings(&mut self) {
        self.store.save_settings(&self.settings);
        self.settings_changed = true;
    }

    fn run_search(&mut self) {
        let terms = search::terms(&self.query);
        let kind = match self.view {
            View::Docs(k) => k,
            _ => None,
        };
        let mut hits: Vec<(u32, usize)> = Vec::new();
        for (i, d) in self.docs.iter().enumerate() {
            if kind.is_some_and(|k| d.kind != k) {
                continue;
            }
            if let Some(l) = &self.loc_filter {
                if !d.path.starts_with(l.as_str()) {
                    continue;
                }
            }
            if let Some(s) = search::score_doc(d, &terms, self.names_only) {
                hits.push((s, i));
            }
        }
        let docs = &self.docs;
        match self.sort {
            Sort::Relevance => hits.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then(docs[b.1].modified.cmp(&docs[a.1].modified))
            }),
            Sort::Newest => hits.sort_by(|a, b| docs[b.1].modified.cmp(&docs[a.1].modified)),
            Sort::Name => hits.sort_by(|a, b| docs[a.1].name_f.cmp(&docs[b.1].name_f)),
            Sort::Largest => hits.sort_by(|a, b| docs[b.1].size.cmp(&docs[a.1].size)),
        }
        self.doc_results = hits.into_iter().map(|h| h.1).collect();

        let mterms = search::terms(&self.mail_query);
        let mut mhits: Vec<(u32, usize)> = Vec::new();
        for (i, m) in self.mails.iter().enumerate() {
            if let Some(s) = &self.mail_src_filter {
                if &m.source != s {
                    continue;
                }
            }
            if self.mail_with_att && m.attachments.is_empty() {
                continue;
            }
            if let Some(s) = search::score_mail(m, &mterms) {
                mhits.push((s, i));
            }
        }
        let mails = &self.mails;
        match self.sort {
            Sort::Relevance if !mterms.is_empty() => mhits.sort_by(|a, b| {
                b.0.cmp(&a.0).then(mails[b.1].date.cmp(&mails[a.1].date))
            }),
            Sort::Name => mhits.sort_by(|a, b| mails[a.1].subject.cmp(&mails[b.1].subject)),
            Sort::Largest => mhits.sort_by(|a, b| {
                mails[b.1]
                    .attachments
                    .len()
                    .cmp(&mails[a.1].attachments.len())
                    .then(mails[b.1].date.cmp(&mails[a.1].date))
            }),
            _ => mhits.sort_by(|a, b| mails[b.1].date.cmp(&mails[a.1].date)),
        }
        self.mail_results = mhits.into_iter().map(|h| h.1).collect();
        if self.shot.is_some() && self.sel_doc.is_none() && !self.query.is_empty() {
            self.sel_doc = self.doc_results.first().copied();
        }
        if self.shot.is_some() && self.sel_mail.is_none() && !self.mail_query.is_empty() {
            self.sel_mail = self.mail_results.first().copied();
        }
    }

    fn maybe_search(&mut self, ctx: &egui::Context) {
        if !self.dirty {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.last_edit >= 0.12 {
            self.dirty = false;
            self.run_search();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }

    fn touch(&mut self, ctx: &egui::Context) {
        self.dirty = true;
        self.last_edit = ctx.input(|i| i.time);
    }

    // ------------------------------------------------------------ sidebar

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
            ui.painter().image(self.logo.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            ui.label(RichText::new("DocZilla").font(bold(15.0)).color(TEXT));
        });
        ui.add_space(10.0);

        section_label(ui, "Dokumente");
        let total = self.docs.len();
        if nav_item(ui, self.view == View::Docs(None), None, "Alle Dokumente", Some(total)).clicked() {
            self.set_view(View::Docs(None), ui.ctx());
        }
        for k in Kind::ALL {
            if k == Kind::Image && !self.settings.include_images && !self.kind_counts.contains_key(&k) {
                continue;
            }
            let n = self.kind_counts.get(&k).copied().unwrap_or(0);
            if nav_item(ui, self.view == View::Docs(Some(k)), Some(kind_color(k)), k.label(), Some(n)).clicked() {
                self.set_view(View::Docs(Some(k)), ui.ctx());
            }
        }
        ui.add_space(8.0);
        section_label(ui, "E-Mail");
        if nav_item(ui, self.view == View::Mails, Some(MAIL_COLOR), "Lokales Postfach", Some(self.mails.len())).clicked() {
            self.set_view(View::Mails, ui.ctx());
        }
        ui.add_space(8.0);
        section_label(ui, "Einstellungen");
        let n_places = self.settings.locations.iter().filter(|l| l.enabled).count()
            + self.settings.mail_sources.iter().filter(|l| l.enabled).count();
        if nav_item(ui, self.view == View::Places, None, "Suchorte", Some(n_places)).clicked() {
            self.view = View::Places;
        }
    }

    fn set_view(&mut self, v: View, _ctx: &egui::Context) {
        if self.view != v {
            self.view = v;
            self.sel_doc = None;
            self.dirty = true;
            self.last_edit = f64::NEG_INFINITY;
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            if let Some(job) = &self.job {
                let g = job.progress.lock().unwrap();
                let (phase, count, current) = (g.phase.clone(), g.count, g.current.clone());
                drop(g);
                let kind = job.kind;
                ui.add(egui::Spinner::new().size(12.0).color(WEAK));
                let mut line = phase;
                if kind == JobKind::Index {
                    line = format!("{line}  {} erfasst  {current}", fmt_num(count));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if kind == JobKind::Index && ui.small_button("Abbrechen").clicked() {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.add(egui::Label::new(RichText::new(line).color(TEXT_DIM).size(12.0)).truncate());
                });
            } else {
                let when = if self.last_indexed > 0 {
                    format!("Index vom {}", fmt_date(self.last_indexed))
                } else {
                    "Noch kein Index".into()
                };
                ui.label(
                    RichText::new(format!(
                        "{} Dokumente, {} E-Mails  ·  {when}",
                        fmt_num(self.docs.len()),
                        fmt_num(self.mails.len())
                    ))
                    .color(TEXT_DIM)
                    .size(12.0),
                );
                if self.settings_changed {
                    ui.label(RichText::new("·  Suchorte geändert").color(WARN).size(12.0));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Index aktualisieren").clicked() {
                        self.start_index(&ctx);
                    }
                });
            }
        });
    }

    // ------------------------------------------------------------ toolbar

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mail = self.view == View::Mails;
        let (title, n) = match self.view {
            View::Docs(None) => ("Alle Dokumente".to_string(), self.doc_results.len()),
            View::Docs(Some(k)) => (k.label().to_string(), self.doc_results.len()),
            _ => ("Lokales Postfach".to_string(), self.mail_results.len()),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(bold(16.0)).color(TEXT));
            ui.label(
                RichText::new(if n == 1 { "1 Eintrag".to_string() } else { format!("{} Einträge", fmt_num(n)) })
                    .color(WEAK)
                    .size(12.5),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let hint = if mail { "Betreff, Absender, Text, Anhang" } else { "Dateiname oder Inhalt" };
            let q = if mail { &mut self.mail_query } else { &mut self.query };
            let w = (ui.available_width() * 0.45).clamp(240.0, 520.0);
            let resp = ui.add(
                TextEdit::singleline(q)
                    .hint_text(RichText::new(format!("Suchen: {hint}")).color(WEAK))
                    .desired_width(w)
                    .margin(Margin::symmetric(6, 4)),
            );
            if self.frames < 3 && self.shot.is_none() {
                resp.request_focus();
            }
            let mut changed = resp.changed();
            if !q.is_empty() && ui.small_button("Leeren").clicked() {
                q.clear();
                changed = true;
            }
            if changed {
                self.touch(&ctx);
            }
            ui.add_space(8.0);
            if mail {
                let mut sources: Vec<String> = self.mails.iter().map(|m| m.source.clone()).collect();
                sources.sort();
                sources.dedup();
                let before = self.mail_src_filter.clone();
                egui::ComboBox::from_id_salt("mailsrc")
                    .selected_text(self.mail_src_filter.clone().unwrap_or("Alle Postfächer".into()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.mail_src_filter, None, "Alle Postfächer");
                        for s in sources {
                            ui.selectable_value(&mut self.mail_src_filter, Some(s.clone()), s);
                        }
                    });
                if before != self.mail_src_filter {
                    self.dirty = true;
                }
                if ui.checkbox(&mut self.mail_with_att, "Nur mit Anhang").changed() {
                    self.dirty = true;
                }
            } else {
                let before = self.loc_filter.clone();
                let label = self
                    .loc_filter
                    .as_ref()
                    .map(|p| short_name(p))
                    .unwrap_or("Alle Suchorte".into());
                egui::ComboBox::from_id_salt("loc")
                    .selected_text(label)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.loc_filter, None, "Alle Suchorte");
                        for l in &self.settings.locations {
                            ui.selectable_value(&mut self.loc_filter, Some(l.path.clone()), nice_path(&l.path));
                        }
                    });
                if before != self.loc_filter {
                    self.dirty = true;
                }
                if ui.checkbox(&mut self.names_only, "Nur Dateinamen").changed() {
                    self.dirty = true;
                }
            }
        });
    }

    // ------------------------------------------------------------ tables

    fn empty_state(&mut self, ui: &mut egui::Ui, mail: bool) {
        let ctx = ui.ctx().clone();
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            let loading = self.job.as_ref().is_some_and(|j| j.kind == JobKind::Load);
            let busy = self.job.is_some();
            let has_index = if mail { !self.mails.is_empty() } else { !self.docs.is_empty() };
            let (head, body) = if loading {
                ("Index wird geladen …", "")
            } else if busy {
                ("Suche läuft …", "Die Liste füllt sich, sobald der Durchlauf fertig ist.")
            } else if has_index {
                ("Keine Treffer", "Anderes Suchwort versuchen oder einen Filter entfernen.")
            } else if mail {
                (
                    "Keine E-Mails im Index",
                    "Unter „Suchorte“ ein lokales Postfach (Apple Mail, Thunderbird oder einen Ordner mit .eml/.mbox) auswählen und den Index aktualisieren.",
                )
            } else {
                (
                    "Keine Dokumente im Index",
                    "Unter „Suchorte“ festlegen, welche Ordner durchsucht werden, und den Index aktualisieren. Die Dateien bleiben, wo sie sind.",
                )
            };
            ui.label(RichText::new(head).font(bold(14.0)).color(TEXT_DIM));
            ui.add_space(4.0);
            ui.set_max_width(420.0);
            if !body.is_empty() {
                ui.label(RichText::new(body).color(WEAK).size(12.5));
            }
            if !busy && !has_index {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 260.0).max(0.0) / 2.0);
                    if ui.button("Suchorte …").clicked() {
                        self.view = View::Places;
                    }
                    if primary_button(ui, "Index aktualisieren").clicked() {
                        self.start_index(&ctx);
                    }
                });
            }
        });
    }

    fn header_cell(&mut self, ui: &egui::Ui, r: Rect, label: &str, sort: Option<Sort>, right: bool) {
        let resp = ui.interact(r, ui.scope_id().with(("hdr", label)), if sort.is_some() { Sense::click() } else { Sense::hover() });
        let active = sort.is_some() && sort == Some(self.sort);
        let p = ui.painter();
        if resp.hovered() && sort.is_some() {
            p.rect_filled(r, CornerRadius::ZERO, Color32::from_rgb(0xEA, 0xEC, 0xEA));
        }
        p.line_segment([r.right_top() + Vec2::new(0.0, 4.0), r.right_bottom() - Vec2::new(0.0, 4.0)], Stroke::new(1.0, BORDER));
        let font = if active { bold(12.0) } else { reg(12.0) };
        let (pos, align) = if right {
            (Pos2::new(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER)
        } else {
            (Pos2::new(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER)
        };
        let tr = p.text(pos, align, label, font, TEXT_DIM);
        if active {
            let x = if right { tr.left() - 9.0 } else { tr.right() + 6.0 };
            let c = Pos2::new(x, r.center().y);
            p.add(egui::Shape::convex_polygon(
                vec![c + Vec2::new(-3.5, -2.0), c + Vec2::new(3.5, -2.0), c + Vec2::new(0.0, 2.5)],
                TEXT_DIM,
                Stroke::NONE,
            ));
        }
        if let Some(s) = sort {
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.sort = if self.sort == s { Sort::Relevance } else { s };
                self.dirty = true;
                self.last_edit = f64::NEG_INFINITY;
            }
        }
    }

    fn table_frame(ui: &mut egui::Ui) -> Rect {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::ZERO, HEADER);
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, BORDER));
        p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, BORDER));
        r
    }

    fn doc_list(&mut self, ui: &mut egui::Ui) {
        let hr = Self::table_frame(ui);
        let cols = DocCols::new(hr);
        self.header_cell(ui, cols.name.with_min_x(hr.left()), "Name", Some(Sort::Name), false);
        self.header_cell(ui, cols.dir, "Ort", None, false);
        self.header_cell(ui, cols.date, "Geändert", Some(Sort::Newest), false);
        self.header_cell(ui, cols.size, "Größe", Some(Sort::Largest), true);
        self.header_cell(ui, cols.kind, "Art", None, false);
        if self.doc_results.is_empty() {
            self.empty_state(ui, false);
            return;
        }
        let terms = search::terms(&self.query);
        let row_h = if terms.is_empty() { 24.0 } else { 42.0 };
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, self.doc_results.len(), |ui, range| {
                for i in range {
                    let idx = self.doc_results[i];
                    let d = &self.docs[idx];
                    let resp = doc_row(ui, d, &terms, self.sel_doc == Some(idx), i % 2 == 1, row_h);
                    if resp.clicked() {
                        self.sel_doc = Some(idx);
                    }
                    if resp.double_clicked() {
                        open_path(&d.path);
                    }
                }
            });
    }

    fn mail_list(&mut self, ui: &mut egui::Ui) {
        if !self.mail_denied.is_empty() {
            permission_hint(ui, &self.mail_denied);
            ui.add_space(6.0);
        }
        let hr = Self::table_frame(ui);
        let cols = MailCols::new(hr);
        self.header_cell(ui, cols.subject.with_min_x(hr.left()), "Betreff", Some(Sort::Name), false);
        self.header_cell(ui, cols.from, "Von", None, false);
        self.header_cell(ui, cols.mailbox, "Postfach", None, false);
        self.header_cell(ui, cols.date, "Datum", Some(Sort::Newest), false);
        self.header_cell(ui, cols.att, "Anhänge", Some(Sort::Largest), true);
        if self.mail_results.is_empty() {
            self.empty_state(ui, true);
            return;
        }
        let terms = search::terms(&self.mail_query);
        let row_h = if terms.is_empty() { 24.0 } else { 42.0 };
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, self.mail_results.len(), |ui, range| {
                for i in range {
                    let idx = self.mail_results[i];
                    let m = &self.mails[idx];
                    let resp = mail_row(ui, m, &terms, self.sel_mail == Some(idx), i % 2 == 1, row_h);
                    if resp.clicked() {
                        self.sel_mail = Some(idx);
                    }
                }
            });
    }

    // ------------------------------------------------------------ details

    fn doc_detail(&mut self, ui: &mut egui::Ui, idx: usize) {
        let docs = self.docs.clone();
        let d = &docs[idx];
        let terms = search::terms(&self.query);
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(&d.name).font(bold(14.0)).color(TEXT)).wrap());
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if ui.small_button("Schließen").clicked() {
                    self.sel_doc = None;
                }
            });
        });
        ui.label(RichText::new(d.kind.label()).color(WEAK).size(12.0));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if primary_button(ui, "Öffnen").clicked() {
                open_path(&d.path);
            }
            if ui.button(reveal_label()).clicked() {
                reveal(&d.path);
            }
            if ui.button("Pfad kopieren").clicked() {
                ui.ctx().copy_text(d.path.clone());
            }
        });
        ui.add_space(8.0);
        info_grid(
            ui,
            &[
                ("Ort", nice_path(&d.dir)),
                ("Größe", fmt_size(d.size)),
                ("Geändert", fmt_date(d.modified)),
                ("Format", d.ext.to_uppercase()),
            ],
        );
        if let Some(n) = &d.note {
            ui.add_space(4.0);
            ui.label(RichText::new(n).color(WARN).size(12.0));
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Inhalt").font(bold(12.5)).color(TEXT_DIM));
        preview(ui, &d.text, &terms);
    }

    fn mail_detail(&mut self, ui: &mut egui::Ui, idx: usize) {
        let mails = self.mails.clone();
        let m = &mails[idx];
        let terms = search::terms(&self.mail_query);
        ui.horizontal(|ui| {
            let subj = if m.subject.is_empty() { "(ohne Betreff)" } else { &m.subject };
            ui.add(egui::Label::new(RichText::new(subj).font(bold(14.0)).color(TEXT)).wrap());
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if ui.small_button("Schließen").clicked() {
                    self.sel_mail = None;
                }
            });
        });
        ui.add_space(6.0);
        let mut rows = vec![
            ("Von", m.from.clone()),
            ("An", m.to.clone()),
            ("Datum", fmt_date(m.date)),
            ("Postfach", format!("{} / {}", m.source, m.mailbox)),
        ];
        if !m.attachments.is_empty() {
            rows.push(("Anhänge", m.attachments.join(", ")));
        }
        info_grid(ui, &rows);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(reveal_label()).clicked() {
                reveal(&m.file);
            }
            if m.can_open() && ui.button("Im Mail-Programm öffnen").clicked() {
                open_path(&m.file);
            }
        });
        ui.label(
            RichText::new("Gelesen aus der lokalen Kopie des Postfachs. Es wird nichts verändert.")
                .color(WEAK)
                .size(11.5),
        );
        ui.add_space(6.0);
        preview(ui, &m.body, &terms);
    }

    // ------------------------------------------------------------ places

    fn places(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.label(RichText::new("Suchorte").font(bold(16.0)).color(TEXT));
        ui.label(
            RichText::new("DocZilla kopiert und verschiebt nichts. Es merkt sich nur, wo eine Datei liegt und welche Wörter darin stehen.")
                .color(TEXT_DIM),
        );
        ui.add_space(10.0);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut changed = false;
            group_heading(ui, "Ordner mit Dokumenten", "Unterordner werden mit durchsucht.");
            let mut remove = None;
            let counts: Vec<usize> = self
                .settings
                .locations
                .iter()
                .map(|l| self.docs.iter().filter(|d| d.path.starts_with(l.path.as_str())).count())
                .collect();
            list_box(ui, |ui| {
                if self.settings.locations.is_empty() {
                    ui.label(RichText::new("Noch kein Ordner gewählt.").color(WARN));
                }
                for (i, l) in self.settings.locations.iter_mut().enumerate() {
                    if place_row(ui, l, &format!("{} Dokumente", fmt_num(counts[i])), i % 2 == 1, &mut changed) {
                        remove = Some(i);
                    }
                }
            });
            if let Some(i) = remove {
                self.settings.locations.remove(i);
                changed = true;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Ordner hinzufügen …").clicked() {
                    if let Some(dirs) = rfd::FileDialog::new().set_title("Ordner für DocZilla wählen").pick_folders() {
                        for d in dirs {
                            let p = d.to_string_lossy().into_owned();
                            if !self.settings.locations.iter().any(|l| l.path == p) {
                                self.settings.locations.push(Location { path: p, enabled: true, label: String::new() });
                                changed = true;
                            }
                        }
                    }
                }
                if ui.checkbox(&mut self.settings.include_images, "Bilder und Scans (JPG, PNG, HEIC) aufnehmen").changed() {
                    changed = true;
                }
            });

            ui.add_space(18.0);
            group_heading(
                ui,
                "E-Mail-Postfächer",
                "Gelesen wird die Kopie, die das Mail-Programm auf diesem Computer ablegt. Kein Login, keine Verbindung zum Server.",
            );
            let mut remove = None;
            let counts: Vec<usize> = self
                .settings
                .mail_sources
                .iter()
                .map(|l| {
                    let label = crate::mail::source_label(l);
                    self.mails.iter().filter(|m| m.source == label).count()
                })
                .collect();
            list_box(ui, |ui| {
                if self.settings.mail_sources.is_empty() {
                    ui.label(RichText::new("Kein Postfach gefunden. Einen Ordner mit .eml-, .emlx- oder .mbox-Dateien hinzufügen.").color(WARN));
                }
                for (i, l) in self.settings.mail_sources.iter_mut().enumerate() {
                    if place_row(ui, l, &format!("{} E-Mails", fmt_num(counts[i])), i % 2 == 1, &mut changed) {
                        remove = Some(i);
                    }
                }
            });
            if let Some(i) = remove {
                self.settings.mail_sources.remove(i);
                changed = true;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Mail-Ordner hinzufügen …").clicked() {
                    if let Some(d) = rfd::FileDialog::new().set_title("Ordner mit E-Mails wählen").pick_folder() {
                        let p = d.to_string_lossy().into_owned();
                        if !self.settings.mail_sources.iter().any(|l| l.path == p) {
                            self.settings.mail_sources.push(Location { path: p, enabled: true, label: String::new() });
                            changed = true;
                        }
                    }
                }
                if ui.button("Postfächer automatisch suchen").clicked() {
                    for s in crate::mail::detect_sources() {
                        if !self.settings.mail_sources.iter().any(|l| l.path == s.path) {
                            self.settings.mail_sources.push(s);
                            changed = true;
                        }
                    }
                }
            });
            if !self.mail_denied.is_empty() {
                ui.add_space(8.0);
                permission_hint(ui, &self.mail_denied);
            }

            ui.add_space(18.0);
            group_heading(ui, "Index", "Neue und geänderte Dateien werden erfasst, Unverändertes wird übernommen.");
            ui.horizontal(|ui| {
                if self.job.is_none() && primary_button(ui, "Index jetzt aktualisieren").clicked() {
                    self.start_index(&ctx);
                }
                if self.job.is_some() {
                    ui.label(RichText::new("Läuft gerade …").color(WEAK));
                }
            });
            if !self.errors.is_empty() {
                ui.add_space(6.0);
                egui::CollapsingHeader::new(
                    RichText::new(format!("{} Hinweise beim letzten Durchlauf", self.errors.len())).color(WARN),
                )
                .show(ui, |ui| {
                    for e in self.errors.iter().take(100) {
                        ui.label(RichText::new(e).color(WEAK).size(12.0));
                    }
                });
            }
            if changed {
                self.save_settings();
                self.dirty = true;
            }
        });
    }
}

impl eframe::App for DocApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        self.poll_job(&ctx);
        self.maybe_search(&ctx);

        egui::Panel::bottom("statusbar")
            .exact_size(30.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(STATUSBAR)
                    .inner_margin(Margin { left: 10, right: 10, top: 2, bottom: 4 })
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ui, |ui| self.status_bar(ui));

        egui::Panel::left("sidebar")
            .exact_size(212.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(Margin::symmetric(10, 12))
                    .stroke(Stroke::new(1.0, BORDER)),
            )
            .show(ui, |ui| self.sidebar(ui));

        match self.view {
            View::Places => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(20, 16)))
                    .show(ui, |ui| self.places(ui));
            }
            View::Mails | View::Docs(_) => {
                let mail = self.view == View::Mails;
                let sel = if mail { self.sel_mail } else { self.sel_doc };
                if let Some(idx) = sel {
                    egui::Panel::right("detail")
                        .default_size(360.0)
                        .size_range(280.0..=640.0)
                        .frame(
                            egui::Frame::new()
                                .fill(Color32::from_rgb(0xFA, 0xFB, 0xFA))
                                .inner_margin(Margin::same(14))
                                .stroke(Stroke::new(1.0, BORDER)),
                        )
                        .show(ui, |ui| {
                            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                                if mail {
                                    self.mail_detail(ui, idx)
                                } else {
                                    self.doc_detail(ui, idx)
                                }
                            });
                        });
                }
                egui::Panel::top("toolbar")
                    .resizable(false)
                    .frame(
                        egui::Frame::new()
                            .fill(TOOLBAR)
                            .inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 })
                            .stroke(Stroke::new(1.0, BORDER)),
                    )
                    .show(ui, |ui| self.toolbar(ui));
                egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ui, |ui| {
                    if mail {
                        self.mail_list(ui)
                    } else {
                        self.doc_list(ui)
                    }
                });
            }
        }

        if let Some(path) = self.shot.clone() {
            ctx.request_repaint();
            if self.frames >= 120 && !self.shot_sent {
                self.shot_sent = true;
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.size;
                    let mut bytes = Vec::with_capacity(w * h * 4);
                    for c in &img.pixels {
                        bytes.extend_from_slice(&c.to_srgba_unmultiplied());
                    }
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                        Some(im) => {
                            if let Err(e) = im.save(&path) {
                                eprintln!("Screenshot konnte nicht gespeichert werden: {e}");
                                std::process::exit(1);
                            }
                        }
                        None => std::process::exit(1),
                    }
                    std::process::exit(0);
                });
            }
        }
    }
}

// ---------------------------------------------------------------- widgets

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Im Finder zeigen"
    } else {
        "Im Ordner zeigen"
    }
}

fn short_name(p: &str) -> String {
    std::path::Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string())
}

fn section_label(ui: &mut egui::Ui, t: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(t).color(WEAK).size(11.5).strong());
    ui.add_space(1.0);
}

fn nav_item(ui: &mut egui::Ui, selected: bool, color: Option<Color32>, label: &str, count: Option<usize>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(4), SIDEBAR_SEL);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(0xE2, 0xE5, 0xE3));
    }
    if color == Some(MAIL_COLOR) {
        let glyph = Rect::from_center_size(Pos2::new(rect.left() + 14.0, rect.center().y), Vec2::new(13.0, 10.0));
        mail_glyph(p, glyph, MAIL_COLOR);
    } else if color.is_none() && label == "Suchorte" {
        let glyph = Rect::from_center_size(Pos2::new(rect.left() + 14.0, rect.center().y), Vec2::new(13.0, 10.0));
        folder_glyph(p, glyph, WEAK);
    } else {
        let glyph = Rect::from_center_size(Pos2::new(rect.left() + 14.0, rect.center().y), Vec2::new(10.0, 12.0));
        page_glyph(p, glyph, color.unwrap_or(WEAK));
    }
    p.text(
        Pos2::new(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        reg(13.0),
        TEXT,
    );
    if let Some(c) = count {
        p.text(
            Pos2::new(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            fmt_num(c),
            reg(11.5),
            WEAK,
        );
    }
    resp
}

/// A small page outline with a folded corner, tinted by file type.
fn page_glyph(p: &egui::Painter, r: Rect, c: Color32) {
    let f = r.width() * 0.35;
    let pts = vec![
        r.left_top(),
        Pos2::new(r.right() - f, r.top()),
        Pos2::new(r.right(), r.top() + f),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    p.add(egui::Shape::convex_polygon(pts[..5].to_vec(), Color32::WHITE, Stroke::NONE));
    p.add(egui::Shape::line(pts, Stroke::new(1.0, c)));
    p.line_segment(
        [Pos2::new(r.right() - f, r.top()), Pos2::new(r.right() - f, r.top() + f)],
        Stroke::new(1.0, c),
    );
    p.line_segment(
        [Pos2::new(r.right() - f, r.top() + f), Pos2::new(r.right(), r.top() + f)],
        Stroke::new(1.0, c),
    );
    p.rect_filled(
        Rect::from_min_max(Pos2::new(r.left() + 2.0, r.bottom() - 4.5), Pos2::new(r.right() - 2.0, r.bottom() - 2.0)),
        CornerRadius::ZERO,
        c,
    );
}

fn folder_glyph(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.0, c);
    let tab = Rect::from_min_size(r.min, Vec2::new(r.width() * 0.45, 3.0));
    p.rect_stroke(tab, CornerRadius::same(1), s, egui::StrokeKind::Inside);
    let body = Rect::from_min_max(r.min + Vec2::new(0.0, 2.0), r.max);
    p.rect_filled(body, CornerRadius::same(1), Color32::WHITE);
    p.rect_stroke(body, CornerRadius::same(1), s, egui::StrokeKind::Inside);
}

fn mail_glyph(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.0, c);
    p.rect_filled(r, CornerRadius::same(1), Color32::WHITE);
    p.rect_stroke(r, CornerRadius::same(1), s, egui::StrokeKind::Inside);
    p.line_segment([r.left_top(), r.center() + Vec2::new(0.0, 1.0)], s);
    p.line_segment([r.right_top(), r.center() + Vec2::new(0.0, 1.0)], s);
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(ON_ACCENT))
            .fill(ACCENT)
            .stroke(Stroke::new(1.0, Color32::from_rgb(0x24, 0x66, 0x40)))
            .corner_radius(CornerRadius::same(4)),
    )
}

fn group_heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).font(bold(13.5)).color(TEXT));
    ui.label(RichText::new(sub).color(WEAK).size(12.0));
    ui.add_space(4.0);
}

fn list_box(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::same(1))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        });
}

/// One search place row with on/off box; returns true when "Entfernen" was clicked.
fn place_row(ui: &mut egui::Ui, l: &mut Location, count: &str, zebra: bool, changed: &mut bool) -> bool {
    let mut remove = false;
    egui::Frame::new()
        .fill(if zebra { ZEBRA } else { Color32::WHITE })
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui.checkbox(&mut l.enabled, "").changed() {
                    *changed = true;
                }
                let title = if l.label.is_empty() { short_name(&l.path) } else { l.label.clone() };
                ui.label(RichText::new(title).color(if l.enabled { TEXT } else { WEAK }));
                ui.label(RichText::new(nice_path(&l.path)).color(WEAK).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Entfernen").clicked() {
                        remove = true;
                    }
                    ui.label(RichText::new(count).color(TEXT_DIM).size(12.0));
                });
            });
        });
    remove
}

fn permission_hint(ui: &mut egui::Ui, denied: &[String]) {
    egui::Frame::new()
        .fill(Color32::from_rgb(0xFF, 0xF6, 0xE0))
        .stroke(Stroke::new(1.0, Color32::from_rgb(0xE3, 0xC9, 0x8A)))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("Kein Lesezugriff auf: {}", denied.join(", ")))
                    .font(bold(13.0))
                    .color(WARN),
            );
            ui.label(
                RichText::new("macOS schützt das Mail-Postfach. Unter Systemeinstellungen › Datenschutz & Sicherheit › Festplattenvollzugriff DocZilla erlauben und den Index danach neu erstellen. DocZilla liest nur.")
                    .color(TEXT_DIM)
                    .size(12.0),
            );
            if cfg!(target_os = "macos") && ui.button("Systemeinstellungen öffnen").clicked() {
                open_privacy_settings();
            }
        });
}

fn line_job(text: &str, font: FontId, color: Color32, width: f32) -> LayoutJob {
    let mut j = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    j.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    j
}

fn put_text(p: &egui::Painter, pos: Pos2, mut job: LayoutJob, width: f32, right: bool) {
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    let g = p.layout_job(job);
    let pos = if right { Pos2::new(pos.x - g.size().x, pos.y) } else { pos };
    p.galley(pos, g, TEXT);
}

struct DocCols {
    name: Rect,
    dir: Rect,
    date: Rect,
    size: Rect,
    kind: Rect,
}

impl DocCols {
    fn new(r: Rect) -> DocCols {
        let fixed = 128.0 + 76.0 + 130.0;
        let flex = (r.width() - fixed).max(200.0);
        let name_w = flex * 0.56;
        let mut x = r.left();
        let mut take = |w: f32| {
            let c = Rect::from_min_max(Pos2::new(x, r.top()), Pos2::new(x + w, r.bottom()));
            x += w;
            c
        };
        DocCols {
            name: take(name_w),
            dir: take(flex - name_w),
            date: take(128.0),
            size: take(76.0),
            kind: take(130.0),
        }
    }
}

struct MailCols {
    subject: Rect,
    from: Rect,
    mailbox: Rect,
    date: Rect,
    att: Rect,
}

impl MailCols {
    fn new(r: Rect) -> MailCols {
        let fixed = 120.0 + 128.0 + 76.0;
        let flex = (r.width() - fixed).max(200.0);
        let sw = flex * 0.58;
        let mut x = r.left();
        let mut take = |w: f32| {
            let c = Rect::from_min_max(Pos2::new(x, r.top()), Pos2::new(x + w, r.bottom()));
            x += w;
            c
        };
        MailCols {
            subject: take(sw),
            from: take(flex - sw),
            mailbox: take(120.0),
            date: take(128.0),
            att: take(76.0),
        }
    }
}

fn row_base(ui: &mut egui::Ui, h: f32, selected: bool, zebra: bool) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    let fill = if selected {
        SEL
    } else if resp.hovered() {
        HOVER
    } else if zebra {
        ZEBRA
    } else {
        Color32::WHITE
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    (rect, resp)
}

fn doc_row(ui: &mut egui::Ui, d: &DocEntry, terms: &[String], selected: bool, zebra: bool, h: f32) -> egui::Response {
    let (rect, resp) = row_base(ui, h, selected, zebra);
    let p = ui.painter().clone();
    let c = DocCols::new(rect);
    let y = rect.top() + 5.0;
    let glyph = Rect::from_min_size(Pos2::new(c.name.left() + 9.0, y + 1.0), Vec2::new(10.0, 12.0));
    page_glyph(&p, glyph, kind_color(d.kind));
    let nx = c.name.left() + 27.0;
    put_text(&p, Pos2::new(nx, y), line_job(&d.name, reg(13.0), TEXT, 0.0), c.name.right() - nx - 8.0, false);
    put_text(&p, Pos2::new(c.dir.left() + 8.0, y), line_job(&nice_path(&d.dir), reg(12.5), WEAK, 0.0), c.dir.width() - 16.0, false);
    put_text(&p, Pos2::new(c.date.left() + 8.0, y), line_job(&fmt_date(d.modified), reg(12.5), TEXT_DIM, 0.0), c.date.width() - 12.0, false);
    put_text(&p, Pos2::new(c.size.right() - 8.0, y), line_job(&fmt_size(d.size), reg(12.5), TEXT_DIM, 0.0), c.size.width() - 12.0, true);
    put_text(&p, Pos2::new(c.kind.left() + 8.0, y), line_job(&format!("{}-Datei", d.ext.to_uppercase()), reg(12.5), WEAK, 0.0), c.kind.width() - 12.0, false);
    if !terms.is_empty() {
        let job = match search::snippet(&d.text, &d.text_f, terms) {
            Some(s) => search::highlight_job(&s, terms, reg(12.0), WEAK, HIT_BG, HIT_FG),
            None => LayoutJob::single_section(
                d.note.clone().unwrap_or_else(|| "Treffer im Dateinamen oder Ordner".into()),
                TextFormat::simple(reg(12.0), WEAK),
            ),
        };
        put_text(&p, Pos2::new(nx, y + 18.0), job, c.dir.right() - nx - 8.0, false);
    }
    resp
}

fn mail_row(ui: &mut egui::Ui, m: &MailEntry, terms: &[String], selected: bool, zebra: bool, h: f32) -> egui::Response {
    let (rect, resp) = row_base(ui, h, selected, zebra);
    let p = ui.painter().clone();
    let c = MailCols::new(rect);
    let y = rect.top() + 5.0;
    mail_glyph(&p, Rect::from_min_size(Pos2::new(c.subject.left() + 8.0, y + 2.0), Vec2::new(13.0, 10.0)), MAIL_COLOR);
    let nx = c.subject.left() + 27.0;
    let subj = if m.subject.is_empty() { "(ohne Betreff)" } else { &m.subject };
    put_text(&p, Pos2::new(nx, y), search::highlight_job(subj, terms, reg(13.0), TEXT, HIT_BG, HIT_FG), c.subject.right() - nx - 8.0, false);
    put_text(&p, Pos2::new(c.from.left() + 8.0, y), search::highlight_job(&m.from, terms, reg(12.5), TEXT_DIM, HIT_BG, HIT_FG), c.from.width() - 16.0, false);
    put_text(&p, Pos2::new(c.mailbox.left() + 8.0, y), line_job(&m.mailbox, reg(12.5), WEAK, 0.0), c.mailbox.width() - 12.0, false);
    put_text(&p, Pos2::new(c.date.left() + 8.0, y), line_job(&fmt_date(m.date), reg(12.5), TEXT_DIM, 0.0), c.date.width() - 12.0, false);
    if !m.attachments.is_empty() {
        put_text(&p, Pos2::new(c.att.right() - 8.0, y), line_job(&m.attachments.len().to_string(), reg(12.5), TEXT_DIM, 0.0), c.att.width() - 12.0, true);
    }
    if !terms.is_empty() {
        let job = match search::snippet(&m.body, &m.body_f, terms) {
            Some(s) => search::highlight_job(&s, terms, reg(12.0), WEAK, HIT_BG, HIT_FG),
            None => {
                let t: String = m.body.chars().take(200).collect::<String>().replace('\n', " ");
                LayoutJob::single_section(t, TextFormat::simple(reg(12.0), WEAK))
            }
        };
        put_text(&p, Pos2::new(nx, y + 18.0), job, c.from.right() - nx - 8.0, false);
    }
    resp
}

fn info_grid(ui: &mut egui::Ui, rows: &[(&str, String)]) {
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            for (k, v) in rows.iter().filter(|(_, v)| !v.trim().is_empty()) {
                ui.label(RichText::new(*k).color(WEAK).size(12.0));
                ui.add(egui::Label::new(RichText::new(v).color(TEXT).size(12.5)).wrap());
                ui.end_row();
            }
        });
}

fn preview(ui: &mut egui::Ui, text: &str, terms: &[String]) {
    if text.trim().is_empty() {
        ui.label(RichText::new("Kein Text vorhanden.").color(WEAK));
        return;
    }
    let mut end = text.len().min(30_000);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut job = search::highlight_job(&text[..end], terms, reg(12.5), TEXT, HIT_BG, HIT_FG);
    job.wrap.max_width = ui.available_width();
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(job).wrap());
            if end < text.len() {
                ui.label(RichText::new("(gekürzt)").color(WEAK).size(11.5));
            }
        });
}
