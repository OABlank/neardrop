use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use neardrop::i18n::{self, texts, Lang};
use neardrop::netinfo;
use neardrop::platform;
use neardrop::session::ShareSession;
use neardrop::state::{AppState, UiEvent};

pub fn run(state: Arc<AppState>, rx: Receiver<UiEvent>, demo: bool) -> Result<(), eframe::Error> {
    let icon = icon_data();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NearDrop")
            .with_inner_size([440.0, 760.0])
            .with_min_inner_size([400.0, 640.0])
            .with_position(egui::pos2(48.0, 36.0))
            .with_decorations(false)
            .with_resizable(true)
            .with_icon(icon),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "NearDrop",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(NearDropApp::new(state, rx, demo)))
        }),
    )
}

struct NearDropApp {
    state: Arc<AppState>,
    rx: Receiver<UiEvent>,
    lang: Lang,
    inbox_edit: String,
    port_edit: String,
    shell: bool,
    startup: bool,
    allow_public: bool,
    status: String,
    status_until: Option<Instant>,
    qr_main: Option<(String, egui::TextureHandle)>,
    qr_send: Option<(String, egui::TextureHandle)>,
    send_session: Option<Arc<ShareSession>>,
    demo: bool,
    demo_applied: bool,
    confirm_rotate: bool,
    quit: bool,
    pending_toast: Vec<String>,
    toast_at: Option<Instant>,
    /// Adapter list is slow on Windows (`GetAdaptersAddresses`). Keep it off the drag path.
    lan_ips: Vec<std::net::Ipv4Addr>,
    lan_ips_at: Option<Instant>,
    #[cfg(windows)]
    tray: Option<tray_icon::TrayIcon>,
    #[cfg(windows)]
    tray_lang: Option<Lang>,
}

impl NearDropApp {
    fn new(state: Arc<AppState>, rx: Receiver<UiEvent>, demo: bool) -> Self {
        let cfg = state.config.read();
        let lang = cfg.lang();
        let inbox_edit = cfg.inbox_dir.display().to_string();
        let port_edit = cfg.port.to_string();
        let shell = cfg.shell_integration;
        let startup = cfg.run_at_startup;
        let allow_public = cfg.allow_public_peers;
        drop(cfg);
        Self {
            state,
            rx,
            lang,
            inbox_edit,
            port_edit,
            shell,
            startup,
            allow_public,
            status: String::new(),
            status_until: None,
            qr_main: None,
            qr_send: None,
            send_session: None,
            demo,
            demo_applied: false,
            confirm_rotate: false,
            quit: false,
            pending_toast: Vec::new(),
            toast_at: None,
            lan_ips: Vec::new(),
            lan_ips_at: None,
            #[cfg(windows)]
            tray: None,
            #[cfg(windows)]
            tray_lang: None,
        }
    }

    fn t(&self) -> &'static i18n::Texts {
        texts(self.lang)
    }

    fn refresh_lan_ips(&mut self) {
        let due = self
            .lan_ips_at
            .map(|at| at.elapsed() >= Duration::from_secs(2))
            .unwrap_or(true);
        if due {
            self.lan_ips = netinfo::lan_ipv4s();
            self.lan_ips_at = Some(Instant::now());
        }
    }

    fn note(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.status_until = Some(Instant::now() + Duration::from_secs(2));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                UiEvent::Received(files) => {
                    for f in files {
                        self.pending_toast.push(f.name);
                    }
                    self.toast_at = Some(Instant::now() + Duration::from_millis(700));
                }
                UiEvent::Session(session) => {
                    self.send_session = Some(session);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                }
                UiEvent::OpenInbox => {
                    let path = self.state.config.read().inbox_dir.clone();
                    platform::open_folder(&path);
                }
                UiEvent::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                UiEvent::Status(text) => self.note(text),
            }
        }
        if let Some(when) = self.toast_at {
            if Instant::now() >= when {
                let names = std::mem::take(&mut self.pending_toast);
                self.toast_at = None;
                if !names.is_empty() {
                    let body = i18n::received_line(self.lang, &names);
                    platform::show_toast(self.t().toast_title, &body, self.t().toast_action);
                }
            }
        }
        if self.demo && !self.demo_applied {
            if let Some(session) = &self.send_session {
                if let Some(file) = session.files.first() {
                    file.bytes_sent.store(
                        file.size.saturating_mul(62) / 100,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                }
                self.demo_applied = true;
            }
        }
        #[cfg(windows)]
        self.poll_tray(ctx);
    }

    #[cfg(windows)]
    fn poll_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() || self.tray_lang != Some(self.lang) {
            self.tray = build_tray(self.t());
            self.tray_lang = Some(self.lang);
        }
        while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            let id = event.id.0.clone();
            match id.as_str() {
                "open" => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                "inbox" => {
                    let path = self.state.config.read().inbox_dir.clone();
                    platform::open_folder(&path);
                }
                "quit" => {
                    self.quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
        let _ = tray_icon::TrayIconEvent::receiver().try_recv();
    }

    fn save_cfg(&self) {
        if let Err(err) = self.state.config.read().save() {
            tracing::warn!("config save: {err}");
        }
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.state.config.write().language = lang.code().to_string();
        self.save_cfg();
        if self.shell {
            let exe = std::env::current_exe().unwrap_or_default();
            let _ = platform::register_shell(&exe, self.t().menu_send);
        }
    }

    fn apply_inbox(&mut self) {
        let path = std::path::PathBuf::from(self.inbox_edit.trim());
        if path.as_os_str().is_empty() {
            return;
        }
        if let Err(err) = std::fs::create_dir_all(&path) {
            self.note(err.to_string());
            return;
        }
        self.state.config.write().inbox_dir = path;
        self.save_cfg();
        self.note(self.t().copied);
    }

    fn rotate(&mut self) {
        {
            let mut cfg = self.state.config.write();
            cfg.device_token = neardrop::util::random_hex(32);
        }
        self.save_cfg();
        self.state.pairing.issue();
        self.confirm_rotate = false;
        self.qr_main = None;
        self.note(self.t().rotate_token);
    }
}

impl eframe::App for NearDropApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.refresh_lan_ips();
        // Wake only for progress and toasts. Mouse and drag events repaint on their own,
        // and a continuous request would keep the GPU swapping while the window is idle.
        let interval = if self.send_session.is_some() || self.toast_at.is_some() {
            100
        } else {
            500
        };
        ctx.request_repaint_after(Duration::from_millis(interval));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(16))
            .show(ui, |ui| {
                self.title_bar(ui);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.body(ui);
                    });
            });
        self.send_viewport(&ctx);
    }
}

impl NearDropApp {
    fn title_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let width = ui.available_width();
        let rect = ui.allocate_rect(
            egui::Rect::from_min_size(ui.cursor().min, egui::vec2(width, 28.0)),
            egui::Sense::click_and_drag(),
        );
        // Once, on the press that starts the drag. `dragged()` is true every frame,
        // and each `StartDrag` posts another WM_NCLBUTTONDOWN, which restarts the
        // OS move loop and waits out a vsync'd redraw. That is the stutter.
        if rect.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let painter = ui.painter_at(rect.rect);
        painter.text(
            rect.rect.left_center() + egui::vec2(0.0, 0.0),
            egui::Align2::LEFT_CENTER,
            "NearDrop",
            egui::FontId::proportional(15.0),
            TEXT,
        );
        let mut right = rect.rect.right();
        let close = self.chip(ui, &painter, &mut right, "×");
        let min = self.chip(ui, &painter, &mut right, "–");
        let en = self.lang_chip(ui, &painter, &mut right, "EN", self.lang == Lang::En);
        let ru = self.lang_chip(ui, &painter, &mut right, "RU", self.lang == Lang::Ru);
        if close.clicked() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if min.clicked() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if en.clicked() {
            self.set_lang(Lang::En);
        }
        if ru.clicked() {
            self.set_lang(Lang::Ru);
        }
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t.subtitle).color(MUTED).size(13.0));
        let _ = t;
    }

    fn chip(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        right: &mut f32,
        label: &str,
    ) -> egui::Response {
        self.lang_chip(ui, painter, right, label, false)
    }

    fn lang_chip(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        right: &mut f32,
        label: &str,
        on: bool,
    ) -> egui::Response {
        let w = 28.0;
        *right -= w + 4.0;
        let rect = egui::Rect::from_min_size(
            egui::pos2(*right, painter.clip_rect().top()),
            egui::vec2(w, 22.0),
        );
        let resp = ui.interact(rect, ui.scope_id().with(label), egui::Sense::click());
        let color = if on || resp.hovered() { TEXT } else { MUTED };
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(13.0),
            color,
        );
        resp
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let port = self.state.port();
        let pref = self.state.config.read().preferred_ip.clone();
        let ips = self.lan_ips.clone();
        let ip = netinfo::choose_ip(&ips, pref.as_deref());
        let token = self.state.config.read().device_token.clone();
        let base = ip
            .map(|ip| format!("http://{ip}:{port}"))
            .unwrap_or_default();
        let web = if base.is_empty() {
            String::new()
        } else {
            format!("{base}/w?k={token}&lang={}", self.lang.code())
        };
        let host = format!("{}.local", self.state.host_label);

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let url = web.clone();
                if !url.is_empty() {
                    let tex = cached_qr(ui.ctx(), &mut self.qr_main, &url, "qr-main");
                    ui.add(egui::Image::new(&tex).fit_to_exact_size(egui::vec2(132.0, 132.0)));
                }
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            rect.center(),
                            4.0,
                            if ip.is_some() { OK } else { MUTED },
                        );
                        ui.label(
                            if self
                                .state
                                .bound_port
                                .load(std::sync::atomic::Ordering::Relaxed)
                                == 0
                            {
                                t.offline
                            } else if ip.is_some() {
                                t.online
                            } else {
                                t.no_network
                            },
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(if base.is_empty() {
                                "—".into()
                            } else {
                                base.clone()
                            })
                            .size(13.0),
                        )
                        .wrap(),
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{}  {host}:{port}", t.mdns))
                                .color(MUTED)
                                .size(12.0),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add(egui::Label::new(egui::RichText::new(t.wifi).color(MUTED).size(12.0)).wrap());
            if ips.len() > 1 {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for cand in &ips {
                        let on = ip == Some(*cand);
                        let mark = if on {
                            format!("● {cand}")
                        } else {
                            format!("○ {cand}")
                        };
                        if ui.small_button(mark).clicked() {
                            self.state.config.write().preferred_ip = Some(cand.to_string());
                            self.save_cfg();
                            self.qr_main = None;
                        }
                    }
                });
            }
        });

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new(t.pairing).color(MUTED).size(12.0));
            let (code, left) = self.state.pairing.current();
            code_boxes(ui, &code);
            ui.label(
                egui::RichText::new(format!(
                    "{:02}:{:02}",
                    left.as_secs() / 60,
                    left.as_secs() % 60
                ))
                .color(MUTED)
                .size(12.0),
            );
            ui.horizontal(|ui| {
                if ui.button(t.copy).clicked() {
                    ui.ctx().copy_text(code.clone());
                    self.note(t.copied);
                }
                if ui.button(t.new_code).clicked() {
                    self.state.pairing.issue();
                }
            });
        });

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new(t.address).color(MUTED).size(12.0));
            ui.label(
                egui::RichText::new(if base.is_empty() {
                    "—".into()
                } else {
                    base.clone()
                })
                .size(13.0),
            );
            if ui.button(t.copy_address).clicked() {
                ui.ctx().copy_text(base.clone());
                self.note(t.copied);
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new(t.token).color(MUTED).size(12.0));
            ui.label(egui::RichText::new(mask_token(&token)).size(13.0));
            if ui.button(t.copy_token).clicked() {
                ui.ctx().copy_text(token.clone());
                self.note(t.copied);
            }
            if self.confirm_rotate {
                ui.label(
                    egui::RichText::new(t.rotate_confirm)
                        .color(MUTED)
                        .size(12.0),
                );
                ui.horizontal(|ui| {
                    if primary(ui, t.rotate_yes).clicked() {
                        self.rotate();
                    }
                    if ui.button(t.cancel).clicked() {
                        self.confirm_rotate = false;
                    }
                });
            } else if ui.button(t.rotate_token).clicked() {
                self.confirm_rotate = true;
            }
        });

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new(t.recent).color(MUTED).size(12.0));
            let recent = self.state.received.lock().clone();
            if recent.is_empty() {
                ui.label(egui::RichText::new(t.no_recent).color(MUTED));
            } else {
                for file in recent.iter().take(6) {
                    ui.horizontal(|ui| {
                        ui.label(file.name.clone());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(i18n::format_bytes(file.bytes, self.lang))
                                    .color(MUTED)
                                    .size(12.0),
                            );
                        });
                    });
                }
            }
        });

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new(t.inbox).color(MUTED).size(12.0));
            ui.text_edit_singleline(&mut self.inbox_edit);
            ui.horizontal(|ui| {
                if ui.button(t.browse).clicked() {
                    if let Some(path) = platform::pick_folder() {
                        self.inbox_edit = path.display().to_string();
                        self.apply_inbox();
                    } else {
                        #[cfg(not(windows))]
                        self.note(t.windows_only);
                    }
                }
                if ui.button(t.open_folder).clicked() {
                    self.apply_inbox();
                    platform::open_folder(&self.state.config.read().inbox_dir);
                }
            });
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t.port).color(MUTED).size(12.0));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.port_edit).desired_width(80.0));
                if ui.button(t.copy).clicked() {
                    if let Ok(port) = self.port_edit.trim().parse::<u16>() {
                        if port > 0 {
                            self.state.config.write().port = port;
                            self.save_cfg();
                            self.note(t.port_hint);
                        }
                    }
                }
            });
            if self.port_edit.trim() != self.state.port().to_string()
                && self
                    .state
                    .bound_port
                    .load(std::sync::atomic::Ordering::Relaxed)
                    != 0
            {
                ui.label(egui::RichText::new(t.port_hint).color(MUTED).size(12.0));
            }
        });

        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new(t.security).color(MUTED).size(12.0));
            if ui.checkbox(&mut self.startup, t.startup).changed() {
                self.state.config.write().run_at_startup = self.startup;
                self.save_cfg();
                let exe = std::env::current_exe().unwrap_or_default();
                let _ = platform::set_startup(self.startup, &exe);
                #[cfg(not(windows))]
                self.note(t.windows_only);
            }
            if ui.checkbox(&mut self.shell, t.shell).changed() {
                self.state.config.write().shell_integration = self.shell;
                self.save_cfg();
                let exe = std::env::current_exe().unwrap_or_default();
                if self.shell {
                    let _ = platform::register_shell(&exe, t.menu_send);
                } else {
                    let _ = platform::unregister_shell();
                }
                #[cfg(not(windows))]
                self.note(t.windows_only);
            }
            if ui
                .checkbox(&mut self.allow_public, t.allow_public)
                .changed()
            {
                self.state.config.write().allow_public_peers = self.allow_public;
                self.save_cfg();
            }
            if ui.button(t.firewall).clicked() {
                let exe = std::env::current_exe().unwrap_or_default();
                platform::elevate_firewall(&exe);
                #[cfg(not(windows))]
                self.note(t.windows_only);
            }
        });

        if let Some(until) = self.status_until {
            if Instant::now() > until {
                self.status.clear();
                self.status_until = None;
            }
        }
        if !self.status.is_empty() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(&self.status).color(MUTED));
        }
        ui.add_space(12.0);
    }

    fn send_viewport(&mut self, ctx: &egui::Context) {
        let Some(session) = self.send_session.clone() else {
            return;
        };
        let lang = self.lang;
        let t = texts(lang);
        let port = self.state.port();
        let pref = self.state.config.read().preferred_ip.clone();
        let ip = netinfo::choose_ip(&self.lan_ips, pref.as_deref());
        let url = ip
            .map(|ip| {
                format!(
                    "http://{ip}:{port}/s/{}?k={}&lang={}",
                    session.id,
                    session.key,
                    lang.code()
                )
            })
            .unwrap_or_default();
        let mut qr = self.qr_send.clone();
        let mut close = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("neardrop-send"),
            egui::ViewportBuilder::default()
                .with_title(t.send_title)
                .with_inner_size([420.0, 680.0])
                .with_position(egui::pos2(520.0, 36.0))
                .with_decorations(false)
                .with_resizable(true),
            |ui, _class| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(BG).inner_margin(18))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(t.close).clicked() {
                                        close = true;
                                    }
                                    let drag = ui.allocate_response(
                                        egui::vec2(ui.available_width(), 28.0),
                                        egui::Sense::click_and_drag(),
                                    );
                                    ui.painter().text(
                                        drag.rect.left_center(),
                                        egui::Align2::LEFT_CENTER,
                                        t.send_title,
                                        egui::FontId::proportional(18.0),
                                        TEXT,
                                    );
                                    if drag.drag_started() {
                                        ui.ctx()
                                            .send_viewport_cmd(egui::ViewportCommand::StartDrag);
                                    }
                                },
                            );
                        });
                        ui.label(egui::RichText::new(t.scan).color(MUTED));
                        ui.add_space(8.0);
                        if !url.is_empty() {
                            let tex = cached_qr(ui.ctx(), &mut qr, &url, "qr-send");
                            ui.vertical_centered(|ui| {
                                ui.add(
                                    egui::Image::new(&tex)
                                        .fit_to_exact_size(egui::vec2(240.0, 240.0)),
                                );
                            });
                        }
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(t.link_ttl).color(MUTED).size(12.0));
                        ui.label(egui::RichText::new(t.wifi).color(MUTED).size(12.0));
                        ui.add_space(8.0);
                        let total = session.total_size().max(1);
                        let mut sent_sum = 0u64;
                        for file in &session.files {
                            let sent = file.sent();
                            sent_sum += sent;
                            ui.label(file.name.clone());
                            let frac = if file.size == 0 {
                                1.0
                            } else {
                                (sent as f32 / file.size as f32).clamp(0.0, 1.0)
                            };
                            bar(ui, frac);
                            let label = if sent == 0 {
                                format!("{}   {}", t.waiting, i18n::format_bytes(file.size, lang))
                            } else {
                                format!(
                                    "{} / {}",
                                    i18n::format_bytes(sent, lang),
                                    i18n::format_bytes(file.size, lang)
                                )
                            };
                            ui.label(egui::RichText::new(label).color(MUTED).size(12.0));
                            ui.add_space(6.0);
                        }
                        let overall = (sent_sum as f32 / total as f32).clamp(0.0, 1.0);
                        ui.label(
                            egui::RichText::new(format!("{}  {:.0}%", t.overall, overall * 100.0))
                                .size(13.0),
                        );
                        bar(ui, overall);
                    });
            },
        );
        self.qr_send = qr;
        if close {
            self.state.sessions.remove(&session.id);
            self.send_session = None;
            self.qr_send = None;
        }
    }
}

fn cached_qr(
    ctx: &egui::Context,
    slot: &mut Option<(String, egui::TextureHandle)>,
    url: &str,
    id: &str,
) -> egui::TextureHandle {
    if let Some((prev, tex)) = slot {
        if prev == url {
            return tex.clone();
        }
    }
    let image = qr_image(url);
    let tex = ctx.load_texture(id, image, egui::TextureOptions::NEAREST);
    *slot = Some((url.to_string(), tex.clone()));
    tex
}

fn qr_image(data: &str) -> egui::ColorImage {
    let code = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::M)
        .or_else(|_| qrcode::QrCode::new(b"neardrop"))
        .expect("qr");
    let quiet = 2i32;
    let modules = code.width() as i32;
    let side = (modules + quiet * 2) as usize;
    let scale = 4usize;
    let dim = side * scale;
    let mut pixels = Vec::with_capacity(dim * dim);
    for y in 0..dim {
        for x in 0..dim {
            let mx = (x / scale) as i32 - quiet;
            let my = (y / scale) as i32 - quiet;
            let dark = mx >= 0
                && my >= 0
                && mx < modules
                && my < modules
                && code[(mx as usize, my as usize)] == qrcode::Color::Dark;
            pixels.push(if dark {
                egui::Color32::from_rgb(12, 12, 14)
            } else {
                egui::Color32::WHITE
            });
        }
    }
    egui::ColorImage::new([dim, dim], pixels)
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(16)
        .inner_margin(14)
        .stroke(egui::Stroke::new(1.0, LINE))
        .show(ui, add);
}

fn bar(ui: &mut egui::Ui, frac: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 3.0, egui::Color32::from_rgb(42, 42, 48));
    let mut fill = rect;
    fill.max.x = rect.min.x + rect.width() * frac.clamp(0.0, 1.0);
    ui.painter().rect_filled(fill, 3.0, egui::Color32::WHITE);
}

fn code_boxes(ui: &mut egui::Ui, code: &str) {
    ui.horizontal(|ui| {
        for ch in code.chars() {
            if ch == '-' {
                ui.add_space(8.0);
                continue;
            }
            let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 36.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, 8.0, egui::Color32::from_rgb(28, 28, 32));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                ch.to_string(),
                egui::FontId::proportional(16.0),
                TEXT,
            );
        }
    });
}

fn primary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(BG).size(14.0))
            .fill(TEXT)
            .corner_radius(10),
    )
}

fn mask_token(token: &str) -> String {
    if token.len() < 12 {
        return "••••".into();
    }
    format!("{}…{}", &token[..4], &token[token.len() - 4..])
}

fn icon_data() -> egui::IconData {
    let size = 64;
    egui::IconData {
        rgba: neardrop::iconimg::app_icon_rgba(size),
        width: size,
        height: size,
    }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "noto".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/NotoSans-Regular.subset.ttf"
        ))),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "noto".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "noto".to_owned());
    ctx.set_fonts(fonts);
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG;
    visuals.extreme_bg_color = egui::Color32::from_rgb(16, 16, 18);
    visuals.faint_bg_color = CARD;
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(32, 32, 36);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 46, 52);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(58, 58, 66);
    visuals.selection.bg_fill = TEXT;
    visuals.selection.stroke.color = BG;
    ctx.set_visuals(visuals);
}

const BG: egui::Color32 = egui::Color32::from_rgb(12, 12, 14);
const CARD: egui::Color32 = egui::Color32::from_rgb(22, 22, 26);
const TEXT: egui::Color32 = egui::Color32::from_rgb(244, 244, 245);
const MUTED: egui::Color32 = egui::Color32::from_rgb(155, 155, 164);
const LINE: egui::Color32 = egui::Color32::from_rgb(46, 46, 52);
const OK: egui::Color32 = egui::Color32::from_rgb(61, 220, 151);

#[cfg(windows)]
fn build_tray(t: &i18n::Texts) -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuItem};
    use tray_icon::{Icon, TrayIconBuilder};
    let menu = Menu::new();
    let open = MenuItem::with_id("open", t.tray_open, true, None);
    let inbox = MenuItem::with_id("inbox", t.tray_inbox, true, None);
    let quit = MenuItem::with_id("quit", t.tray_quit, true, None);
    let _ = menu.append(&open);
    let _ = menu.append(&inbox);
    let _ = menu.append(&quit);
    let rgba = neardrop::iconimg::app_icon_rgba(32);
    let icon = Icon::from_rgba(rgba, 32, 32).ok()?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("NearDrop")
        .with_icon(icon)
        .build()
        .ok()
}
