use eframe::egui;

use crate::{cli::ManagerPage, manager::app::ManagerApp};

impl ManagerApp {
    pub(in crate::manager::app) fn update_secondary_page(&mut self, ui: &mut egui::Ui) -> bool {
        let ctx = ui.ctx().clone();
        let mut close = false;
        let mut force_close = false;
        let mut toggle_help = false;
        ctx.input(|input| {
            for event in &input.events {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = event else {
                    continue;
                };
                let ctrl_or_cmd = modifiers.ctrl || modifiers.command;
                match key {
                    egui::Key::Escape => close = true,
                    egui::Key::W if ctrl_or_cmd => force_close = true,
                    egui::Key::Q if !ctrl_or_cmd && !modifiers.alt => close = true,
                    egui::Key::F1 => toggle_help = true,
                    egui::Key::Slash if !ctrl_or_cmd && modifiers.shift => {
                        toggle_help = true;
                    }
                    _ => {}
                }
            }
        });
        if toggle_help {
            self.show_help = !self.show_help;
        }
        if force_close || (close && !self.show_help) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if close && self.show_help {
            self.show_help = false;
        }

        let _panel = egui::CentralPanel::default().show(ui, |ui| {
            let _layout = ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                self.render_status_bar(ui);
                let _content = ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.render_top_bar(ui);
                    match self.page {
                        ManagerPage::Status => self.render_status_page(ui),
                        ManagerPage::About => self.render_about_page(ui),
                        ManagerPage::Clips => {}
                    }
                });
            });
        });
        self.render_help(&ctx);
        false
    }

    pub(in crate::manager::app) fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        let previous_page = self.page;
        drop(ui.horizontal(|ui| {
            let heading_height = ui.text_style_height(&egui::TextStyle::Heading);
            let logo_size = egui::vec2(heading_height, heading_height);
            if let Some(logo) = self.icons.logo.as_ref() {
                let (rect, _) = ui.allocate_exact_size(logo_size, egui::Sense::hover());
                egui::Image::new(logo).paint_at(ui, rect);
            } else {
                let (_id, _rect) = ui.allocate_space(logo_size);
            }
            drop(ui.heading("Clipcat"));

            ui.add_space(12.0);
            drop(ui.separator());
            ui.add_space(8.0);

            if Self::tab_button(
                ui,
                self.icons.logo.as_ref(),
                "Clips",
                self.page == ManagerPage::Clips,
            )
            .clicked()
            {
                self.page = ManagerPage::Clips;
            }
            if Self::tab_button(
                ui,
                self.icons.status.as_ref(),
                "Status",
                self.page == ManagerPage::Status,
            )
            .clicked()
            {
                self.page = ManagerPage::Status;
            }
            if Self::tab_button(
                ui,
                self.icons.about.as_ref(),
                "About",
                self.page == ManagerPage::About,
            )
            .clicked()
            {
                self.page = ManagerPage::About;
            }
        }));
        if self.page != previous_page && self.page == ManagerPage::Status {
            self.refresh_daemon_status();
        }
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
    }

    fn tab_button(
        ui: &mut egui::Ui,
        icon: Option<&egui::TextureHandle>,
        label: &str,
        selected: bool,
    ) -> egui::Response {
        let text = egui::RichText::new(label);
        let button = if let Some(icon) = icon {
            egui::Button::image_and_text(
                egui::Image::new(icon).fit_to_exact_size(egui::vec2(14.0, 14.0)),
                text,
            )
        } else {
            egui::Button::new(text)
        };
        ui.add(button.selected(selected))
    }

    pub(in crate::manager::app) fn render_status_page(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(12));
        let _frame = frame.show(ui, |ui| {
            drop(ui.heading("Status"));
            ui.add_space(8.0);
            let _scroll = egui::ScrollArea::vertical()
                .id_salt("status-page-scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    drop(ui.horizontal(|ui| {
                        if Self::action_button(
                            ui,
                            self.icons.refresh.as_ref(),
                            "Refresh status",
                            true,
                            false,
                        )
                        .on_hover_text("Refresh daemon status")
                        .clicked()
                        {
                            self.refresh_daemon_status();
                        }
                        if ui.button("Toggle watcher").clicked() {
                            match self.client.toggle_watcher_blocking() {
                                Ok(state) => {
                                    self.daemon_status.watcher_state = Some(state);
                                    self.daemon_status.last_error = None;
                                    self.status = format!("Watcher: {state:?}");
                                }
                                Err(err) => {
                                    self.daemon_status.last_error = Some(err.to_string());
                                    self.status = format!("Failed to toggle watcher: {err}");
                                }
                            }
                        }
                    }));
                    ui.add_space(8.0);

                    let watcher = self
                        .daemon_status
                        .watcher_state
                        .map_or_else(|| String::from("Unknown"), |s| format!("{s:?}"));
                    let version = self
                        .daemon_status
                        .daemon_version
                        .clone()
                        .unwrap_or_else(|| String::from("Unknown"));
                    let clips = self
                        .daemon_status
                        .clip_count
                        .map_or_else(|| String::from("Unknown"), |n| n.to_string());
                    let last_error =
                        self.daemon_status.last_error.clone().unwrap_or_else(|| String::from("-"));

                    let _grid = egui::Grid::new("daemon-status-grid")
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            for (k, v) in [
                                ("Daemon endpoint", self.daemon_status.server_endpoint.clone()),
                                ("Daemon version", version),
                                ("Watcher state", watcher),
                                ("Clips (daemon)", clips),
                                ("Config file", self.daemon_status.config_file.clone()),
                                ("Last error", last_error),
                            ] {
                                drop(ui.label(egui::RichText::new(k).strong()));
                                drop(ui.add(egui::Label::new(v).wrap()));
                                ui.end_row();
                            }
                        });
                });
        });
    }

    pub(in crate::manager::app) fn render_about_page(&mut self, ui: &mut egui::Ui) {
        drop(ui.heading("About"));
        ui.add_space(8.0);

        let version = clipcat_base::PROJECT_VERSION;
        let rows = [
            ("Application", clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL.to_owned()),
            ("GUI", format!("{} {version}", clipcat_base::GUI_PROGRAM_NAME)),
            ("Description", String::from("Clipboard manager GUI (manager + tray)")),
            ("License", String::from("GPL-3.0-only")),
            ("Repository", String::from("https://github.com/xrelkd/clipcat")),
            ("Build", crate::shadow::CLAP_LONG_VERSION.to_owned()),
        ];

        drop(ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
            if let Some(logo) = self.icons.logo.as_ref() {
                let size = egui::vec2(96.0, 96.0);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                egui::Image::new(logo).paint_at(ui, rect);
                ui.add_space(16.0);
            }

            let _grid =
                egui::Grid::new("about-grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                    for (key, value) in &rows {
                        drop(ui.label(egui::RichText::new(*key).strong()));
                        drop(ui.add(egui::Label::new(value.clone()).wrap()));
                        ui.end_row();
                    }
                });
        }));

        ui.add_space(12.0);
        if ui.button("Copy debug info").clicked() {
            let base_info = rows
                .iter()
                .map(|(key, value)| format!("{key}: {value}"))
                .collect::<Vec<_>>()
                .join("\n");
            let info = format!(
                "{base_info}\nDaemon endpoint: {}\nDaemon version: {}\nWatcher state: {}\nClips: \
                 {}\nLast error: {}",
                self.daemon_status.server_endpoint,
                self.daemon_status
                    .daemon_version
                    .clone()
                    .unwrap_or_else(|| String::from("Unknown")),
                self.daemon_status
                    .watcher_state
                    .map_or_else(|| String::from("Unknown"), |state| format!("{state:?}")),
                self.daemon_status
                    .clip_count
                    .map_or_else(|| String::from("Unknown"), |count| count.to_string()),
                self.daemon_status.last_error.clone().unwrap_or_else(|| String::from("-")),
            );
            match self.client.insert_blocking(info.into_bytes(), mime::TEXT_PLAIN_UTF_8) {
                Ok(_id) => {
                    self.status = String::from("Debug info inserted into clips");
                }
                Err(err) => {
                    self.status = format!("Failed to insert debug info: {err}");
                }
            }
        }
    }

    pub(in crate::manager::app) fn render_status_bar(&self, ui: &mut egui::Ui) {
        drop(ui.separator());
        drop(ui.horizontal(|ui| {
            let (label, color) =
                match (&self.daemon_status.daemon_version, &self.daemon_status.last_error) {
                    (Some(_), None) => {
                        ("● Connected to clipcatd", egui::Color32::from_rgb(60, 170, 90))
                    }
                    (Some(_), Some(_)) => {
                        ("● Connected (error)", egui::Color32::from_rgb(220, 160, 60))
                    }
                    (None, Some(_)) => {
                        ("● Disconnected from clipcatd", egui::Color32::from_rgb(220, 90, 90))
                    }
                    (None, None) => ("● Not checked", egui::Color32::from_rgb(160, 160, 160)),
                };
            drop(ui.label(egui::RichText::new(label).color(color).small()));
            drop(ui.separator());
            drop(ui.small(format!("{} clips", self.clips.len())));
            drop(ui.separator());
            drop(ui.small(self.daemon_status.server_endpoint.clone()));

            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.status.is_empty() {
                    drop(ui.small(self.status.clone()));
                }
            }));
        }));
    }
}
