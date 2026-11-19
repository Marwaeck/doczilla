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

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Relevance => "Beste Treffer",
            Sort::Newest => "Neueste zuerst",
            Sort::Name => "Name A–Z",
            Sort::Largest => "Größte zuerst",
        }
    }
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
    thumbs: crate::thumbs::Thumbs,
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
        let thumbs = crate::thumbs::Thumbs::new(store.thumb_dir(), cc.egui_ctx.clone());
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
            thumbs,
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
        self.thumbs.clear();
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
        egui::Panel::bottom("status")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ui, |ui| self.status_card(ui));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
        let icon = Rect::from_min_size(rect.min + Vec2::new(0.0, 4.0), Vec2::splat(48.0));
        ui.painter().image(self.logo.id(), icon, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        ui.painter().text(
            Pos2::new(icon.right() + 12.0, icon.top() + 14.0),
            Align2::LEFT_CENTER,
            "DocZilla",
            bold(22.0),
            TEXT,
        );
        ui.painter().text(
            Pos2::new(icon.right() + 12.0, icon.top() + 35.0),
            Align2::LEFT_CENTER,
            "Alles finden. Nichts verschieben.",
            reg(11.5),
            WEAK,
        );
        ui.add_space(14.0);

        section_label(ui, "DOKUMENTE");
        let total = self.docs.len();
        if nav_item(ui, self.view == View::Docs(None), ACCENT, "Alle Dokumente", Some(total)).clicked() {
            self.set_view(View::Docs(None), ui.ctx());
        }
        for k in Kind::ALL {
            if k == Kind::Image && !self.settings.include_images && !self.kind_counts.contains_key(&k) {
                continue;
            }
            let n = self.kind_counts.get(&k).copied().unwrap_or(0);
            if nav_item(ui, self.view == View::Docs(Some(k)), kind_color(k), k.label(), Some(n)).clicked() {
                self.set_view(View::Docs(Some(k)), ui.ctx());
            }
        }
        ui.add_space(10.0);
        section_label(ui, "E-MAILS");
        if nav_item(ui, self.view == View::Mails, MAIL_COLOR, "Postfach durchsuchen", Some(self.mails.len())).clicked() {
            self.set_view(View::Mails, ui.ctx());
        }
        ui.add_space(10.0);
        section_label(ui, "EINSTELLUNGEN");
        let n_places = self.settings.locations.iter().filter(|l| l.enabled).count()
            + self.settings.mail_sources.iter().filter(|l| l.enabled).count();
        if nav_item(ui, self.view == View::Places, WEAK, "Suchorte wählen", Some(n_places)).clicked() {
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

    fn status_card(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical(|ui| {
                    if let Some(job) = &self.job {
                        let g = job.progress.lock().unwrap();
                        let (phase, count, current) = (g.phase.clone(), g.count, g.current.clone());
                        drop(g);
                        let kind = job.kind;
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
                            ui.label(RichText::new(phase).color(TEXT).size(12.5));
                        });
                        if kind == JobKind::Index {
                            ui.label(
                                RichText::new(format!("{} gefunden", fmt_num(count)))
                                    .color(ACCENT)
                                    .size(12.0),
                            );
                            ui.add(
                                egui::Label::new(RichText::new(current).color(WEAK).size(11.0))
                                    .truncate(),
                            );
                            if ui.button("Abbrechen").clicked() {
                                job.cancel.store(true, Ordering::Relaxed);
                            }
                        }
                    } else {
                        ui.label(RichText::new("Suchindex").font(bold(13.0)).color(TEXT));
                        ui.label(
                            RichText::new(format!(
                                "{} Dokumente · {} E-Mails",
                                fmt_num(self.docs.len()),
                                fmt_num(self.mails.len())
                            ))
                            .color(TEXT_DIM)
                            .size(12.0),
                        );
                        let when = if self.last_indexed > 0 {
                            format!("Stand: {}", fmt_date(self.last_indexed))
                        } else {
                            "Noch nicht durchsucht".into()
                        };
                        ui.label(RichText::new(when).color(WEAK).size(11.5));
                        if self.settings_changed {
                            ui.label(
                                RichText::new("Suchorte geändert – bitte aktualisieren")
                                    .color(WARN)
                                    .size(11.5),
                            );
                        }
                        ui.add_space(4.0);
                        if accent_button(ui, "Jetzt aktualisieren", ui.available_width()).clicked() {
                            self.start_index(&ctx);
                        }
                    }
                });
            });
    }

    // ------------------------------------------------------------ top bar

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mail = self.view == View::Mails;
        let (title, sub) = match self.view {
            View::Docs(None) => ("Alle Dokumente".to_string(), self.doc_results.len()),
            View::Docs(Some(k)) => (k.label().to_string(), self.doc_results.len()),
            _ => ("E-Mail-Postfach".to_string(), self.mail_results.len()),
        };
        let wide = ui.available_width() > 900.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(bold(22.0)).color(TEXT));
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("{} Treffer", fmt_num(sub)))
                    .color(ACCENT)
                    .size(13.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let before = self.sort;
                egui::ComboBox::from_id_salt("sort")
                    .selected_text(self.sort.label())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for s in [Sort::Relevance, Sort::Newest, Sort::Name, Sort::Largest] {
                            let label = if mail && s == Sort::Largest {
                                "Mit Anhängen zuerst"
                            } else if mail && s == Sort::Name {
                                "Betreff A–Z"
                            } else {
                                s.label()
                            };
                            ui.selectable_value(&mut self.sort, s, label);
                        }
                    });
                if wide {
                    ui.label(RichText::new("Sortieren:").color(WEAK).size(12.5));
                }
                if !mail {
                    ui.add_space(if wide { 14.0 } else { 6.0 });
                    let mut grid = self.settings.grid_view;
                    if ui.selectable_label(grid, "Kacheln").clicked() {
                        grid = true;
                    }
                    if ui.selectable_label(!grid, "Liste").clicked() {
                        grid = false;
                    }
                    if wide {
                        ui.label(RichText::new("Ansicht:").color(WEAK).size(12.5));
                    }
                    if grid != self.settings.grid_view {
                        self.settings.grid_view = grid;
                        self.store.save_settings(&self.settings);
                    }
                }
                if self.sort != before {
                    self.dirty = true;
                }
            });
        });
        ui.add_space(8.0);

        let hint = if mail {
            "E-Mails durchsuchen: Betreff, Absender, Text, Anhangname …"
        } else {
            "Dokumente durchsuchen: Dateiname oder Inhalt …"
        };
        let q = if mail { &mut self.mail_query } else { &mut self.query };
        let mut changed = false;
        egui::Frame::new()
            .fill(INPUT)
            .stroke(Stroke::new(1.5, Color32::from_rgb(0x2E, 0x5E, 0x40)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    let c = r.center() - Vec2::new(2.0, 2.0);
                    ui.painter().circle_stroke(c, 6.5, Stroke::new(2.0, ACCENT));
                    ui.painter().line_segment(
                        [c + Vec2::new(4.8, 4.8), c + Vec2::new(10.0, 10.0)],
                        Stroke::new(2.4, ACCENT),
                    );
                    let clear_w = if q.is_empty() { 0.0 } else { 30.0 };
                    let resp = ui.add(
                        TextEdit::singleline(q)
                            .hint_text(RichText::new(hint).color(WEAK))
                            .frame(egui::Frame::NONE)
                            .font(reg(17.0))
                            .text_color(TEXT)
                            .desired_width(ui.available_width() - clear_w),
                    );
                    if resp.changed() {
                        changed = true;
                    }
                    if self.frames < 3 && self.shot.is_none() {
                        resp.request_focus();
                    }
                    if !q.is_empty()
                        && ui
                            .add(egui::Button::new(RichText::new("×").color(WEAK)).frame(false))
                            .on_hover_text("Suche leeren")
                            .clicked()
                    {
                        q.clear();
                        changed = true;
                    }
                });
            });
        if changed {
            self.touch(&ctx);
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if mail {
                let sources: Vec<String> = {
                    let mut v: Vec<String> = self.mails.iter().map(|m| m.source.clone()).collect();
                    v.sort();
                    v.dedup();
                    v
                };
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
                ui.label(
                    RichText::new("🔒 Nur lesend – E-Mails werden weder geöffnet noch verändert, kein Login")
                        .color(WEAK)
                        .size(12.0),
                );
            } else {
                let before = self.loc_filter.clone();
                let label = self
                    .loc_filter
                    .as_ref()
                    .map(|p| nice_path(p))
                    .unwrap_or("Alle Suchorte".into());
                egui::ComboBox::from_id_salt("loc")
                    .selected_text(label)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.loc_filter, None, "Alle Suchorte");
                        for l in &self.settings.locations {
                            ui.selectable_value(&mut self.loc_filter, Some(l.path.clone()), nice_path(&l.path));
                        }
                    });
                if before != self.loc_filter {
                    self.dirty = true;
                }
                if ui.checkbox(&mut self.names_only, "Nur in Dateinamen").changed() {
                    self.dirty = true;
                }
                ui.add(
                    egui::Label::new(
                        RichText::new("Dateien bleiben an ihrem Ort – DocZilla merkt sich nur, wo sie liegen")
                            .color(WEAK)
                            .size(12.0),
                    )
                    .truncate(),
                );
            }
        });
        ui.add_space(6.0);
    }

    // ------------------------------------------------------------ lists

    fn empty_state(&mut self, ui: &mut egui::Ui, mail: bool) {
        let ctx = ui.ctx().clone();
        ui.add_space(50.0);
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(110.0), Sense::hover());
            ui.painter().image(self.logo.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            ui.add_space(14.0);
            let loading = self.job.as_ref().is_some_and(|j| j.kind == JobKind::Load);
            let busy = self.job.is_some();
            let has_index = if mail { !self.mails.is_empty() } else { !self.docs.is_empty() };
            let (head, body) = if loading {
                ("Index wird geladen …", "Einen Moment, gleich geht's los.")
            } else if busy {
                ("DocZilla sucht gerade …", "Die Trefferliste füllt sich, sobald die Suche fertig ist.")
            } else if has_index {
                ("Keine Treffer", "Versuche ein anderes Wort oder entferne einen Filter.")
            } else if mail {
                (
                    "Noch keine E-Mails im Index",
                    "Wähle unter „Suchorte“ dein Mail-Postfach (Apple Mail, Thunderbird oder einen Ordner mit .eml/.mbox) und starte die Suche. Deine E-Mails werden nur gelesen, nie verändert.",
                )
            } else {
                (
                    "Noch keine Dokumente im Index",
                    "Wähle unter „Suchorte“, in welchen Ordnern DocZilla suchen soll, und starte die Suche. Deine Dateien bleiben genau dort, wo sie sind.",
                )
            };
            ui.label(RichText::new(head).font(bold(20.0)).color(TEXT));
            ui.add_space(6.0);
            ui.set_max_width(460.0);
            ui.label(RichText::new(body).color(TEXT_DIM).size(14.0));
            if !busy && !has_index {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 330.0).max(0.0) / 2.0);
                    if accent_button(ui, "Jetzt durchsuchen", 160.0).clicked() {
                        self.start_index(&ctx);
                    }
                    if ui
                        .add_sized([160.0, 34.0], egui::Button::new("Suchorte wählen"))
                        .clicked()
                    {
                        self.view = View::Places;
                    }
                });
            }
        });
    }

    fn doc_list(&mut self, ui: &mut egui::Ui) {
        if self.doc_results.is_empty() {
            self.empty_state(ui, false);
            return;
        }
        let terms = search::terms(&self.query);
        if self.settings.grid_view {
            self.doc_grid(ui);
            return;
        }
        let row_h = 92.0;
        ui.spacing_mut().item_spacing.y = 6.0;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, self.doc_results.len(), |ui, range| {
                for i in range {
                    let idx = self.doc_results[i];
                    let d = &self.docs[idx];
                    let selected = self.sel_doc == Some(idx);
                    let thumb = self.thumbs.get(d);
                    let resp = doc_row(ui, d, thumb, &terms, selected, row_h);
                    if resp.clicked() {
                        self.sel_doc = Some(idx);
                    }
                    if resp.double_clicked() {
                        open_path(&d.path);
                    }
                }
            });
    }

    fn doc_grid(&mut self, ui: &mut egui::Ui) {
        let (tile_w, tile_h, gap) = (178.0f32, 250.0f32, 12.0f32);
        let avail = ui.available_width() - 14.0;
        let cols = ((avail + gap) / (tile_w + gap)).floor().max(1.0) as usize;
        let tw = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
        let n = self.doc_results.len();
        let rows = n.div_ceil(cols);
        ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, tile_h, rows, |ui, range| {
                for r in range {
                    ui.horizontal(|ui| {
                        for c in 0..cols {
                            let i = r * cols + c;
                            if i >= n {
                                break;
                            }
                            let idx = self.doc_results[i];
                            let d = &self.docs[idx];
                            let thumb = self.thumbs.get(d);
                            let resp = doc_tile(ui, d, thumb, self.sel_doc == Some(idx), tw, tile_h);
                            if resp.clicked() {
                                self.sel_doc = Some(idx);
                            }
                            if resp.double_clicked() {
                                open_path(&d.path);
                            }
                        }
                    });
                }
            });
    }

    fn mail_list(&mut self, ui: &mut egui::Ui) {
        if !self.mail_denied.is_empty() {
            permission_hint(ui, &self.mail_denied);
            ui.add_space(8.0);
        }
        if self.mail_results.is_empty() {
            self.empty_state(ui, true);
            return;
        }
        let terms = search::terms(&self.mail_query);
        let row_h = 74.0;
        ui.spacing_mut().item_spacing.y = 6.0;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, self.mail_results.len(), |ui, range| {
                for i in range {
                    let idx = self.mail_results[i];
                    let m = &self.mails[idx];
                    let resp = mail_row(ui, m, &terms, self.sel_mail == Some(idx), row_h);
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
        let thumb = self.thumbs.get(d);
        let w = ui.available_width();
        let (pr, presp) = ui.allocate_exact_size(Vec2::new(w, (w * 1.15).min(400.0)), Sense::click());
        ui.painter().rect_filled(pr, CornerRadius::same(10), Color32::from_rgb(0x0C, 0x12, 0x0E));
        paint_thumb(ui.painter(), pr.shrink(12.0), d, thumb);
        if presp.on_hover_text("Doppelklick öffnet die Datei").double_clicked() {
            open_path(&d.path);
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            badge(ui, &d.ext, kind_color(d.kind), Vec2::new(48.0, 48.0));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(&d.name).font(bold(16.0)).color(TEXT)).wrap());
                ui.label(RichText::new(d.kind.label()).color(kind_color(d.kind)).size(12.5));
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if ui.add(egui::Button::new(RichText::new("×").color(WEAK)).frame(false)).clicked() {
                    self.sel_doc = None;
                }
            });
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if accent_button(ui, "Öffnen", 90.0).clicked() {
                open_path(&d.path);
            }
            if ui.button(reveal_label()).clicked() {
                reveal(&d.path);
            }
            if ui.button("Pfad kopieren").clicked() {
                ui.ctx().copy_text(d.path.clone());
            }
        });
        ui.add_space(10.0);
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
            ui.add_space(6.0);
            ui.label(RichText::new(format!("ⓘ {n}")).color(WARN).size(12.0));
        }
        ui.add_space(10.0);
        ui.separator();
        ui.label(RichText::new("Inhalt (Vorschau)").font(bold(13.0)).color(TEXT));
        ui.add_space(4.0);
        preview(ui, &d.text, &terms);
    }

    fn mail_detail(&mut self, ui: &mut egui::Ui, idx: usize) {
        let mails = self.mails.clone();
        let m = &mails[idx];
        let terms = search::terms(&self.mail_query);
        ui.horizontal(|ui| {
            envelope(ui, Vec2::new(48.0, 48.0));
            ui.vertical(|ui| {
                let subj = if m.subject.is_empty() { "(ohne Betreff)" } else { &m.subject };
                ui.add(egui::Label::new(RichText::new(subj).font(bold(16.0)).color(TEXT)).wrap());
                ui.label(RichText::new(format!("{} · {}", m.source, m.mailbox)).color(MAIL_COLOR).size(12.5));
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if ui.add(egui::Button::new(RichText::new("×").color(WEAK)).frame(false)).clicked() {
                    self.sel_mail = None;
                }
            });
        });
        ui.add_space(10.0);
        let mut rows = vec![
            ("Von", m.from.clone()),
            ("An", m.to.clone()),
            ("Datum", fmt_date(m.date)),
        ];
        if !m.attachments.is_empty() {
            rows.push(("Anhänge", m.attachments.join(", ")));
        }
        info_grid(ui, &rows);
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(reveal_label()).clicked() {
                reveal(&m.file);
            }
            if m.can_open() && ui.button("In Mail-Programm öffnen").clicked() {
                open_path(&m.file);
            }
        });
        ui.label(
            RichText::new("Vorschau aus dem lokalen Postfach – nur gelesen, nichts wird verändert.")
                .color(WEAK)
                .size(11.5),
        );
        ui.add_space(8.0);
        ui.separator();
        preview(ui, &m.body, &terms);
    }

    // ------------------------------------------------------------ places

    fn places(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.label(RichText::new("Suchorte").font(bold(22.0)).color(TEXT));
        ui.label(
            RichText::new("Lege fest, wo DocZilla nach Dokumenten und E-Mails suchen soll. Es wird nichts kopiert oder verschoben – DocZilla merkt sich nur, wo etwas liegt und welche Wörter darin stehen.")
                .color(TEXT_DIM),
        );
        ui.add_space(12.0);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut changed = false;
            card(ui, |ui| {
                ui.label(RichText::new("Ordner mit Dokumenten").font(bold(16.0)).color(TEXT));
                ui.label(RichText::new("Unterordner werden automatisch mit durchsucht.").color(WEAK).size(12.5));
                ui.add_space(8.0);
                let mut remove = None;
                for (i, l) in self.settings.locations.iter_mut().enumerate() {
                    let count = self.docs.iter().filter(|d| d.path.starts_with(l.path.as_str())).count();
                    if place_row(ui, l, &format!("{} Dokumente", fmt_num(count)), &mut changed) {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    self.settings.locations.remove(i);
                    changed = true;
                }
                if self.settings.locations.is_empty() {
                    ui.label(RichText::new("Noch kein Ordner gewählt.").color(WARN));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, "+ Ordner hinzufügen …", 190.0).clicked() {
                        if let Some(dirs) = rfd::FileDialog::new()
                            .set_title("Ordner für DocZilla wählen")
                            .pick_folders()
                        {
                            for d in dirs {
                                let p = d.to_string_lossy().into_owned();
                                if !self.settings.locations.iter().any(|l| l.path == p) {
                                    self.settings.locations.push(Location { path: p, enabled: true, label: String::new() });
                                    changed = true;
                                }
                            }
                        }
                    }
                    if ui.checkbox(&mut self.settings.include_images, "Bilder & Scans (JPG, PNG, HEIC …) mit aufnehmen").changed() {
                        changed = true;
                    }
                });
            });
            ui.add_space(12.0);
            card(ui, |ui| {
                ui.label(RichText::new("E-Mail-Postfächer (lokal, nur lesend)").font(bold(16.0)).color(TEXT));
                ui.label(
                    RichText::new("DocZilla liest die Kopie, die dein Mail-Programm auf diesem Computer ablegt. Kein Login, keine Verbindung zum Mail-Server, keine Änderung an deinen E-Mails.")
                        .color(WEAK)
                        .size(12.5),
                );
                ui.add_space(8.0);
                let mut remove = None;
                for (i, l) in self.settings.mail_sources.iter_mut().enumerate() {
                    let label = crate::mail::source_label(l);
                    let count = self.mails.iter().filter(|m| m.source == label).count();
                    if place_row(ui, l, &format!("{} E-Mails", fmt_num(count)), &mut changed) {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    self.settings.mail_sources.remove(i);
                    changed = true;
                }
                if self.settings.mail_sources.is_empty() {
                    ui.label(RichText::new("Kein Postfach gefunden. Füge einen Ordner mit E-Mails hinzu (.eml, .emlx oder .mbox).").color(WARN));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, "+ Mail-Ordner hinzufügen …", 210.0).clicked() {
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
            });
            ui.add_space(12.0);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Suchindex aktualisieren").font(bold(16.0)).color(TEXT));
                        ui.label(RichText::new("Neue und geänderte Dateien werden erfasst; Unverändertes wird übernommen.").color(WEAK).size(12.5));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.job.is_none() && accent_button(ui, "Jetzt durchsuchen", 170.0).clicked() {
                            self.start_index(&ctx);
                        }
                    });
                });
                if !self.errors.is_empty() {
                    ui.add_space(6.0);
                    egui::CollapsingHeader::new(
                        RichText::new(format!("{} Hinweise beim letzten Durchsuchen", self.errors.len())).color(WARN),
                    )
                    .show(ui, |ui| {
                        for e in self.errors.iter().take(100) {
                            ui.label(RichText::new(e).color(WEAK).size(12.0));
                        }
                    });
                }
            });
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
        self.thumbs.poll(&ctx);
        self.maybe_search(&ctx);

        egui::Panel::left("sidebar")
            .exact_size(256.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(14)))
            .show(ui, |ui| self.sidebar(ui));

        let central = egui::Frame::new().fill(BG).inner_margin(Margin {
            left: 22,
            right: 22,
            top: 18,
            bottom: 12,
        });
        match self.view {
            View::Places => {
                egui::CentralPanel::default().frame(central).show(ui, |ui| self.places(ui));
            }
            View::Mails | View::Docs(_) => {
                let mail = self.view == View::Mails;
                let sel = if mail { self.sel_mail } else { self.sel_doc };
                if let Some(idx) = sel {
                    egui::Panel::right("detail")
                        .default_size(390.0)
                        .size_range(300.0..=640.0)
                        .frame(
                            egui::Frame::new()
                                .fill(Color32::from_rgb(0x12, 0x19, 0x15))
                                .inner_margin(Margin::same(18))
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
                egui::CentralPanel::default().frame(central).show(ui, |ui| {
                    self.top_bar(ui);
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
            let t = ctx.input(|i| i.time);
            let settled = self.job.is_none() && !self.thumbs.busy();
            if self.frames >= 120 && !self.shot_sent && (settled || t > 8.0) {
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

fn section_label(ui: &mut egui::Ui, t: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(t).color(WEAK).size(11.0).strong());
    ui.add_space(2.0);
}

fn nav_item(ui: &mut egui::Ui, selected: bool, color: Color32, label: &str, count: Option<usize>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 31.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(8), ACCENT_DARK);
        p.rect_filled(
            Rect::from_min_size(rect.min + Vec2::new(0.0, 7.0), Vec2::new(3.0, rect.height() - 14.0)),
            CornerRadius::same(2),
            ACCENT,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), CARD);
    }
    p.circle_filled(Pos2::new(rect.left() + 17.0, rect.center().y), 4.5, color);
    p.text(
        Pos2::new(rect.left() + 31.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        if selected { bold(14.0) } else { reg(14.0) },
        if selected { TEXT } else { TEXT_DIM },
    );
    if let Some(c) = count {
        p.text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            fmt_num(c),
            reg(12.0),
            if selected { ACCENT } else { WEAK },
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn accent_button(ui: &mut egui::Ui, text: &str, width: f32) -> egui::Response {
    ui.add_sized(
        [width, 34.0],
        egui::Button::new(RichText::new(text).font(bold(14.0)).color(ON_ACCENT))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(8)),
    )
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// One search place with on/off switch; returns true when "Entfernen" was clicked.
fn place_row(ui: &mut egui::Ui, l: &mut Location, count: &str, changed: &mut bool) -> bool {
    let mut remove = false;
    egui::Frame::new()
        .fill(INPUT)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui.checkbox(&mut l.enabled, "").changed() {
                    *changed = true;
                }
                let (r, _) = ui.allocate_exact_size(Vec2::new(22.0, 18.0), Sense::hover());
                folder_icon(ui.painter(), r, if l.enabled { ACCENT } else { WEAK });
                ui.vertical(|ui| {
                    let title = if l.label.is_empty() {
                        std::path::Path::new(&l.path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or(l.path.clone())
                    } else {
                        l.label.clone()
                    };
                    ui.label(RichText::new(title).font(bold(14.0)).color(if l.enabled { TEXT } else { WEAK }));
                    ui.label(RichText::new(nice_path(&l.path)).color(WEAK).size(12.0));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Entfernen").clicked() {
                        remove = true;
                    }
                    ui.label(RichText::new(count).color(TEXT_DIM).size(12.5));
                });
            });
        });
    ui.add_space(4.0);
    remove
}

fn folder_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let tab = Rect::from_min_size(r.min + Vec2::new(1.0, 1.0), Vec2::new(9.0, 5.0));
    p.rect_filled(tab, CornerRadius::same(2), c);
    p.rect_filled(
        Rect::from_min_max(r.min + Vec2::new(1.0, 4.0), r.max - Vec2::new(1.0, 1.0)),
        CornerRadius::same(3),
        c,
    );
}

fn permission_hint(ui: &mut egui::Ui, denied: &[String]) {
    egui::Frame::new()
        .fill(Color32::from_rgb(0x2E, 0x26, 0x12))
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x6B, 0x55, 0x1E)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("Kein Lesezugriff auf: {}", denied.join(", ")))
                    .font(bold(14.0))
                    .color(WARN),
            );
            ui.label(
                RichText::new("macOS schützt das Mail-Postfach. Erlaube DocZilla unter Systemeinstellungen › Datenschutz & Sicherheit › Festplattenvollzugriff das Lesen und starte danach die Suche erneut. DocZilla liest nur – es ändert nichts.")
                    .color(TEXT_DIM)
                    .size(12.5),
            );
            if cfg!(target_os = "macos") && ui.button("Systemeinstellungen öffnen").clicked() {
                open_privacy_settings();
            }
        });
}

fn badge(ui: &mut egui::Ui, ext: &str, color: Color32, size: Vec2) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_badge(ui.painter(), r, ext, color);
}

fn paint_badge(p: &egui::Painter, r: Rect, ext: &str, color: Color32) {
    // a page with a folded corner
    let fold = r.width() * 0.28;
    p.rect_filled(r, CornerRadius::same(7), color.gamma_multiply(0.22));
    p.rect_stroke(r, CornerRadius::same(7), Stroke::new(1.2, color.gamma_multiply(0.8)), egui::StrokeKind::Inside);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(r.right() - fold, r.top()),
            Pos2::new(r.right(), r.top() + fold),
            Pos2::new(r.right() - fold, r.top() + fold),
        ],
        color.gamma_multiply(0.8),
        Stroke::NONE,
    ));
    let mut label: String = ext.to_uppercase().chars().take(4).collect();
    if label.is_empty() {
        label = "?".into();
    }
    p.text(
        r.center() + Vec2::new(0.0, 4.0),
        Align2::CENTER_CENTER,
        label,
        bold(if ext.len() > 3 { 10.5 } else { 12.0 }),
        color,
    );
}

fn envelope(ui: &mut egui::Ui, size: Vec2) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_envelope(ui.painter(), r);
}

fn paint_envelope(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, CornerRadius::same(7), MAIL_COLOR.gamma_multiply(0.2));
    let e = r.shrink2(Vec2::new(r.width() * 0.2, r.height() * 0.28));
    let s = Stroke::new(1.8, MAIL_COLOR);
    p.rect_stroke(e, CornerRadius::same(2), s, egui::StrokeKind::Middle);
    p.line_segment([e.left_top(), e.center() + Vec2::new(0.0, 2.0)], s);
    p.line_segment([e.right_top(), e.center() + Vec2::new(0.0, 2.0)], s);
}

fn line_job(text: &str, font: FontId, color: Color32, width: f32) -> LayoutJob {
    let mut j = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    j.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    j
}

fn row_frame(ui: &mut egui::Ui, h: f32, selected: bool) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    let p = ui.painter();
    let fill = if selected {
        Color32::from_rgb(0x1A, 0x33, 0x24)
    } else if resp.hovered() {
        CARD_HOVER
    } else {
        CARD
    };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    if selected {
        p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
    }
    (rect, resp.on_hover_cursor(CursorIcon::PointingHand))
}

fn doc_row(
    ui: &mut egui::Ui,
    d: &DocEntry,
    thumb: Option<(egui::TextureId, Vec2)>,
    terms: &[String],
    selected: bool,
    h: f32,
) -> egui::Response {
    let (rect, resp) = row_frame(ui, h, selected);
    let p = ui.painter().clone();
    let thumb_r = Rect::from_min_size(Pos2::new(rect.left() + 12.0, rect.top() + 8.0), Vec2::new(60.0, h - 16.0));
    paint_thumb(&p, thumb_r, d, thumb);
    let x = thumb_r.right() + 16.0;
    let meta_w = 130.0;
    let w = rect.right() - x - meta_w - 10.0;
    let name = p.layout_job(line_job(&d.name, bold(15.0), TEXT, w));
    p.galley(Pos2::new(x, rect.top() + 18.0), name, TEXT);

    let snip = if terms.is_empty() {
        None
    } else {
        search::snippet(&d.text, &d.text_f, terms)
    };
    let mut job = match &snip {
        Some(s) => search::highlight_job(s, terms, reg(12.5), TEXT_DIM, HIT_BG, HIT_FG),
        None => {
            let t = if !d.text.is_empty() {
                d.text.chars().take(240).collect::<String>().replace('\n', " ")
            } else {
                d.note.clone().unwrap_or_default()
            };
            LayoutJob::single_section(t, TextFormat::simple(reg(12.5), WEAK))
        }
    };
    job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(10.0));
    let g = p.layout_job(job);
    p.galley(Pos2::new(x, rect.top() + 40.0), g, TEXT_DIM);

    let folder = p.layout_job(line_job(&format!("📁 {}", nice_path(&d.dir)), reg(11.5), WEAK, w));
    p.galley(Pos2::new(x, rect.top() + 60.0), folder, WEAK);

    p.text(
        Pos2::new(rect.right() - 14.0, rect.top() + 26.0),
        Align2::RIGHT_CENTER,
        fmt_day(d.modified),
        reg(12.0),
        TEXT_DIM,
    );
    p.text(
        Pos2::new(rect.right() - 14.0, rect.top() + 46.0),
        Align2::RIGHT_CENTER,
        fmt_size(d.size),
        reg(11.5),
        WEAK,
    );
    resp
}

fn mail_row(ui: &mut egui::Ui, m: &MailEntry, terms: &[String], selected: bool, h: f32) -> egui::Response {
    let (rect, resp) = row_frame(ui, h, selected);
    let p = ui.painter().clone();
    let icon = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.center().y - 21.0), Vec2::splat(42.0));
    paint_envelope(&p, icon);
    let x = icon.right() + 14.0;
    let meta_w = 130.0;
    let w = rect.right() - x - meta_w - 10.0;
    let subj = if m.subject.is_empty() { "(ohne Betreff)" } else { &m.subject };
    let mut j = search::highlight_job(subj, terms, bold(15.0), TEXT, HIT_BG, HIT_FG);
    j.wrap = egui::text::TextWrapping::truncate_at_width(w.max(10.0));
    p.galley(Pos2::new(x, rect.top() + 11.0), p.layout_job(j), TEXT);

    let mut j = search::highlight_job(&m.from, terms, reg(12.5), MAIL_COLOR, HIT_BG, HIT_FG);
    j.wrap = egui::text::TextWrapping::truncate_at_width(w.max(10.0));
    p.galley(Pos2::new(x, rect.top() + 32.0), p.layout_job(j), TEXT);

    let snip = if terms.is_empty() {
        None
    } else {
        search::snippet(&m.body, &m.body_f, terms)
    };
    let mut j = match &snip {
        Some(s) => search::highlight_job(s, terms, reg(12.0), WEAK, HIT_BG, HIT_FG),
        None => {
            let t: String = m.body.chars().take(240).collect::<String>().replace('\n', " ");
            LayoutJob::single_section(t, TextFormat::simple(reg(12.0), WEAK))
        }
    };
    j.wrap = egui::text::TextWrapping::truncate_at_width(w.max(10.0));
    p.galley(Pos2::new(x, rect.top() + 51.0), p.layout_job(j), WEAK);

    p.text(
        Pos2::new(rect.right() - 14.0, rect.top() + 19.0),
        Align2::RIGHT_CENTER,
        fmt_day(m.date),
        reg(12.0),
        TEXT_DIM,
    );
    let side = if m.attachments.is_empty() {
        m.mailbox.clone()
    } else {
        format!("📎 {}", m.attachments.len())
    };
    p.text(
        Pos2::new(rect.right() - 14.0, rect.top() + 39.0),
        Align2::RIGHT_CENTER,
        side,
        reg(11.5),
        WEAK,
    );
    resp
}

fn info_grid(ui: &mut egui::Ui, rows: &[(&str, String)]) {
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for (k, v) in rows.iter().filter(|(_, v)| !v.trim().is_empty()) {
                ui.label(RichText::new(*k).color(WEAK).size(12.5));
                ui.add(egui::Label::new(RichText::new(v).color(TEXT).size(13.0)).wrap());
                ui.end_row();
            }
        });
}

fn preview(ui: &mut egui::Ui, text: &str, terms: &[String]) {
    if text.trim().is_empty() {
        ui.label(RichText::new("Kein Text zum Anzeigen.").color(WEAK));
        return;
    }
    let mut end = text.len().min(30_000);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut job = search::highlight_job(&text[..end], terms, reg(13.0), TEXT_DIM, HIT_BG, HIT_FG);
    job.wrap.max_width = ui.available_width();
    egui::Frame::new()
        .fill(INPUT)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(job).wrap());
            if end < text.len() {
                ui.label(RichText::new("… (gekürzt)").color(WEAK).size(12.0));
            }
        });
}

/// Draws the preview picture of a document inside `area`: the real preview when
/// it is ready, otherwise a small page with the document's first lines.
fn paint_thumb(p: &egui::Painter, area: Rect, d: &DocEntry, thumb: Option<(egui::TextureId, Vec2)>) {
    let shadow = Color32::from_black_alpha(90);
    let page = match thumb {
        Some((id, size)) if size.x > 0.0 && size.y > 0.0 => {
            let scale = (area.width() / size.x).min(area.height() / size.y);
            let r = Rect::from_center_size(area.center(), size * scale);
            p.rect_filled(r.translate(Vec2::new(0.0, 2.0)).expand(1.0), CornerRadius::same(3), shadow);
            if d.kind != Kind::Image {
                p.rect_filled(r, CornerRadius::same(2), Color32::WHITE);
            }
            p.image(id, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            r
        }
        _ => {
            let pw = area.width().min(area.height() * 0.76);
            let r = Rect::from_center_size(area.center(), Vec2::new(pw, pw / 0.76));
            p.rect_filled(r.translate(Vec2::new(0.0, 2.0)).expand(1.0), CornerRadius::same(3), shadow);
            p.rect_filled(r, CornerRadius::same(3), Color32::from_rgb(0xF4, 0xF6, 0xF4));
            let fold = (r.width() * 0.2).min(18.0);
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(r.right() - fold, r.top()),
                    Pos2::new(r.right(), r.top()),
                    Pos2::new(r.right(), r.top() + fold),
                ],
                BG,
                Stroke::NONE,
            ));
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(r.right() - fold, r.top()),
                    Pos2::new(r.right(), r.top() + fold),
                    Pos2::new(r.right() - fold, r.top() + fold),
                ],
                Color32::from_rgb(0xC9, 0xD3, 0xCD),
                Stroke::NONE,
            ));
            let pad = (r.width() * 0.1).max(3.0);
            let inner = r.shrink(pad);
            if d.text.trim().is_empty() {
                p.text(
                    inner.center(),
                    Align2::CENTER_CENTER,
                    d.ext.to_uppercase(),
                    bold((r.width() * 0.2).clamp(9.0, 30.0)),
                    kind_color(d.kind).gamma_multiply(0.9),
                );
            } else {
                let fs = (r.width() / 16.0).clamp(4.0, 11.0);
                let text: String = d.text.chars().take(1200).collect();
                let mut job = LayoutJob::single_section(
                    text,
                    TextFormat::simple(reg(fs), Color32::from_rgb(0x55, 0x60, 0x5A)),
                );
                job.wrap.max_width = inner.width() - fold * 0.3;
                job.wrap.max_rows = ((inner.height() - fs) / (fs * 1.2)).floor().max(1.0) as usize;
                job.wrap.break_anywhere = true;
                let g = p.layout_job(job);
                p.with_clip_rect(inner).galley(inner.min + Vec2::new(0.0, fs * 0.6), g, TEXT);
            }
            r
        }
    };
    // file type tag in the corner
    if page.width() >= 30.0 {
        let label: String = d.ext.to_uppercase().chars().take(4).collect();
        let fs = if page.width() > 120.0 { 11.0 } else { 9.0 };
        let g = p.layout_no_wrap(label, bold(fs), Color32::from_rgb(0x08, 0x10, 0x0B));
        let chip = Rect::from_min_size(
            Pos2::new(page.left() - 3.0, page.bottom() - g.size().y - 8.0),
            g.size() + Vec2::new(8.0, 4.0),
        );
        p.rect_filled(chip, CornerRadius::same(3), kind_color(d.kind));
        p.galley(chip.min + Vec2::new(4.0, 2.0), g, TEXT);
    }
}

fn doc_tile(
    ui: &mut egui::Ui,
    d: &DocEntry,
    thumb: Option<(egui::TextureId, Vec2)>,
    selected: bool,
    w: f32,
    h: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let p = ui.painter().clone();
    let fill = if selected {
        Color32::from_rgb(0x1A, 0x33, 0x24)
    } else if resp.hovered() {
        CARD_HOVER
    } else {
        CARD
    };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    if selected {
        p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
    }
    let img = Rect::from_min_max(rect.min + Vec2::new(14.0, 14.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 62.0));
    paint_thumb(&p, img, d, thumb);
    let name = p.layout_job(line_job(&d.name, bold(13.0), TEXT, w - 24.0));
    p.galley(Pos2::new(rect.left() + 12.0, rect.bottom() - 50.0), name, TEXT);
    let meta = p.layout_job(line_job(
        &format!("{}  ·  {}", fmt_day(d.modified), fmt_size(d.size)),
        reg(11.5),
        WEAK,
        w - 24.0,
    ));
    p.galley(Pos2::new(rect.left() + 12.0, rect.bottom() - 28.0), meta, WEAK);
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(nice_path(&d.path))
}
