use clipcat_base::ClipEntryMetadata;
use eframe::egui;
use time::{UtcOffset, format_description::well_known::Rfc3339};

use crate::manager::{
    app::{ClipSortKey, ClipTypeFilter, ImageZoomState, ManagerApp, SortDirection},
    preview::{PreviewContent, PreviewData, render_zoomed_image_preview, zoom_scale_for},
};

impl ManagerApp {
    pub(in crate::manager::app) fn update_clips_page(&mut self, ui: &mut egui::Ui) -> bool {
        let ctx = ui.ctx().clone();
        let mut filtered = self.filtered_clips();
        self.sync_selection(&filtered);
        if self.handle_input(&ctx, &filtered) {
            return true;
        }
        if let Some(selected) = self.selected {
            self.ensure_preview(&ctx, selected);
        }

        let panel = egui::CentralPanel::default().show(ui, |ui| {
            let _layout = ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                self.render_status_bar(ui);
                self.render_actions(&ctx, ui);

                let _content = ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.render_top_bar(ui);
                    self.render_toolbar(ui);

                    // Actions/toolbar may mutate clips in this frame; refresh
                    // the snapshot so the list reflects the latest state
                    // immediately.
                    let filtered = self.filtered_clips();
                    self.sync_selection(&filtered);

                    let total_width = ui.available_width().max(1.0);
                    let gap = 12.0;
                    let left_width = (total_width * 0.42).clamp(300.0, 420.0);
                    let right_width = (total_width - left_width - gap).max(260.0);
                    let body_height = ui.available_height().max(120.0);

                    drop(ui.horizontal(|ui| {
                        drop(ui.allocate_ui_with_layout(
                            egui::vec2(left_width, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.render_list(ui, &filtered);
                            },
                        ));
                        ui.add_space(gap);
                        drop(ui.allocate_ui_with_layout(
                            egui::vec2(right_width, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.render_preview(ui);
                            },
                        ));
                    }));
                });
            });
        });
        drop(panel);
        self.render_help(&ctx);

        filtered = self.filtered_clips();
        self.sync_selection(&filtered);
        if self.pending_activate {
            self.pending_activate = false;
            if self.promote_selected() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return true;
            }
        }
        self.ensure_selected_preview(&ctx);
        false
    }

    pub(in crate::manager::app) fn render_toolbar(&mut self, ui: &mut egui::Ui) {
        let mut refresh_clicked = false;
        let mut toggle_help_clicked = false;
        let mut sort_changed = false;
        let mut type_filter_changed = false;
        drop(ui.horizontal(|ui| {
            drop(ui.label("Search"));
            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                toggle_help_clicked = self.render_toolbar_help_button(ui);
                refresh_clicked = self.render_toolbar_refresh_button(ui);
                sort_changed = self.render_toolbar_sort_controls(ui);
                type_filter_changed = self.render_toolbar_type_filter(ui);
                drop(
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .id(egui::Id::unique("search_box"))
                            .hint_text("Type to filter clips... (Ctrl+F)")
                            .desired_width(ui.available_width()),
                    ),
                );
            }));
        }));
        if toggle_help_clicked {
            self.show_help = !self.show_help;
        }
        if sort_changed {
            let mut clips = std::mem::take(&mut self.clips);
            Self::sort_clips_with_activity(
                clips.as_mut_slice(),
                self.sort_key,
                self.sort_direction,
                &self.activity_rank,
            );
            self.clips = clips;
            self.scroll_to_selected = true;
        }
        if type_filter_changed {
            self.scroll_to_selected = true;
        }
        if refresh_clicked {
            if self.is_editing() {
                self.cancel_edit();
            }
            self.refresh();
        }
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
    }

    fn render_toolbar_help_button(&self, ui: &mut egui::Ui) -> bool {
        let help_btn = if let Some(icon) = self.icons.help.as_ref() {
            let side = ui.spacing().interact_size.y;
            ui.add(
                egui::Button::image(
                    egui::Image::new(icon).fit_to_exact_size(egui::vec2(14.0, 14.0)),
                )
                .small()
                .min_size(egui::vec2(side, side)),
            )
        } else {
            ui.small_button("?")
        };
        help_btn.on_hover_text("Keyboard shortcuts (F1)").clicked()
    }

    fn render_toolbar_refresh_button(&self, ui: &mut egui::Ui) -> bool {
        Self::action_button(ui, self.icons.refresh.as_ref(), "Refresh", true, false)
            .on_hover_text("Refresh clips (Ctrl+R / F5)")
            .clicked()
    }

    fn render_toolbar_sort_controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut sort_changed = false;
        let (direction_icon, direction_fallback, direction_tooltip) = match self.sort_direction {
            SortDirection::Ascending => {
                (self.icons.sort_ascending.as_ref(), "↑", "Sort ascending (click to toggle)")
            }
            SortDirection::Descending => {
                (self.icons.sort_descending.as_ref(), "↓", "Sort descending (click to toggle)")
            }
        };
        let direction_button = if let Some(icon) = direction_icon {
            let side = ui.spacing().interact_size.y;
            ui.add(
                egui::Button::image(
                    egui::Image::new(icon).fit_to_exact_size(egui::vec2(14.0, 14.0)),
                )
                .small()
                .min_size(egui::vec2(side, side)),
            )
        } else {
            ui.small_button(direction_fallback)
        };
        if direction_button.on_hover_text(direction_tooltip).clicked() {
            self.sort_direction = match self.sort_direction {
                SortDirection::Ascending => SortDirection::Descending,
                SortDirection::Descending => SortDirection::Ascending,
            };
            sort_changed = true;
        }

        let previous_sort_key = self.sort_key;
        drop(
            egui::ComboBox::from_id_salt("clip-sort-key")
                .selected_text(self.sort_key.label())
                .width(120.0)
                .show_ui(ui, |ui| {
                    for key in [
                        ClipSortKey::RecentActivity,
                        ClipSortKey::Timestamp,
                        ClipSortKey::Id,
                        ClipSortKey::Type,
                        ClipSortKey::Content,
                    ] {
                        drop(ui.selectable_value(&mut self.sort_key, key, key.label()));
                    }
                }),
        );
        if self.sort_key != previous_sort_key {
            sort_changed = true;
        }

        drop(ui.label("Sort"));
        sort_changed
    }

    fn render_toolbar_type_filter(&mut self, ui: &mut egui::Ui) -> bool {
        let previous_type_filter = self.type_filter;
        drop(
            egui::ComboBox::from_id_salt("clip-type-filter")
                .selected_text(self.type_filter.label())
                .width(96.0)
                .show_ui(ui, |ui| {
                    for filter in [
                        ClipTypeFilter::All,
                        ClipTypeFilter::Text,
                        ClipTypeFilter::Image,
                        ClipTypeFilter::Snippet,
                    ] {
                        let icon = match filter {
                            ClipTypeFilter::All | ClipTypeFilter::Snippet => None,
                            ClipTypeFilter::Text => self.icons.text.as_ref(),
                            ClipTypeFilter::Image => self.icons.image.as_ref(),
                        };
                        let selected = self.type_filter == filter;
                        let clicked = if let Some(icon) = icon {
                            ui.add(
                                egui::Button::image_and_text(
                                    egui::Image::new(icon)
                                        .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                                    filter.label(),
                                )
                                .selected(selected)
                                .frame(false),
                            )
                            .clicked()
                        } else {
                            ui.selectable_label(selected, filter.label()).clicked()
                        };
                        if clicked {
                            self.type_filter = filter;
                        }
                    }
                }),
        );
        drop(ui.label("Show"));
        self.type_filter != previous_type_filter
    }

    pub(in crate::manager::app) fn render_list(
        &mut self,
        ui: &mut egui::Ui,
        filtered: &[ClipEntryMetadata],
    ) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        let _frame = frame.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            drop(ui.horizontal(|ui| {
                drop(ui.heading("Clips"));
                drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.is_multi_selecting() {
                        drop(ui.small(format!("{} selected", self.selection_count())));
                    }
                    drop(ui.small(format!("{}", filtered.len())));
                }));
            }));
            ui.add_space(4.0);
            drop(ui.separator());
            ui.add_space(4.0);

            self.ensure_list_thumbnails(ui.ctx(), filtered);
            let _list = egui::ScrollArea::vertical()
                .id_salt("clips-list")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for clip in filtered {
                        self.render_list_row(ui, clip, filtered);
                    }
                });
            self.scroll_to_selected = false;
        });
    }

    pub(in crate::manager::app) fn render_list_row(
        &mut self,
        ui: &mut egui::Ui,
        clip: &ClipEntryMetadata,
        filtered: &[ClipEntryMetadata],
    ) {
        let preview = clip.preview.trim().replace('\n', " ");
        let label_text = if preview.is_empty() { format!("[{}]", clip.mime) } else { preview };
        let selected = self.is_id_selected(clip.id);
        let mut clicked = false;
        let mut double_clicked = false;

        drop(ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            self.render_list_prefix(ui, clip);

            let width = ui.available_width().max(40.0);
            let button =
                egui::Button::new(egui::RichText::new(label_text).color(ui.visuals().text_color()))
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .min_size(egui::vec2(width, 34.0))
                    .fill(if selected {
                        ui.visuals().selection.bg_fill
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .stroke(if selected {
                        ui.visuals().selection.stroke
                    } else {
                        egui::Stroke::NONE
                    });
            let response =
                ui.add_sized([width, 34.0], button).on_hover_cursor(egui::CursorIcon::PointingHand);
            clicked = response.clicked();
            double_clicked = response.double_clicked();
            if self.scroll_to_selected && self.selected == Some(clip.id) {
                response.scroll_to_me(Some(egui::Align::Center));
            }
        }));

        if double_clicked {
            if self.is_editing() {
                self.cancel_edit();
            }
            self.select_single(clip.id);
            self.pending_activate = true;
            return;
        }
        if clicked {
            let (ctrl_or_cmd, shift) = ui.ctx().input(|input| {
                (input.modifiers.ctrl || input.modifiers.command, input.modifiers.shift)
            });
            if shift {
                if self.edit_state.as_ref().is_some_and(|state| state.id != clip.id) {
                    self.cancel_edit();
                }
                self.select_range(clip.id, filtered);
            } else if ctrl_or_cmd {
                if self.edit_state.as_ref().is_some_and(|state| state.id != clip.id) {
                    self.cancel_edit();
                }
                self.toggle_selected(clip.id);
            } else {
                if self.edit_state.as_ref().is_some_and(|state| state.id != clip.id) {
                    self.cancel_edit();
                }
                self.select_single(clip.id);
            }
        }
    }

    pub(in crate::manager::app) fn render_list_prefix(
        &self,
        ui: &mut egui::Ui,
        clip: &ClipEntryMetadata,
    ) {
        if clip.mime.type_() == mime::IMAGE {
            self.render_list_thumbnail(ui, clip.id);
        } else if let Some(icon) = self.icons.text.as_ref() {
            drop(ui.add_sized(
                [36.0, 32.0],
                egui::Image::new(icon).fit_to_exact_size(egui::vec2(16.0, 16.0)),
            ));
        } else {
            let (_id, _rect) = ui.allocate_space(egui::vec2(36.0, 32.0));
        }

        if let Some(snippet) = clip.category.snippet() {
            let label = if snippet.writable { "S" } else { "S🔒" };
            drop(ui.add_sized(
                [28.0, 32.0],
                egui::Label::new(egui::RichText::new(label).small().strong()),
            ));
        }
    }

    pub(in crate::manager::app) fn render_list_thumbnail(&self, ui: &mut egui::Ui, id: u64) {
        if let Some(PreviewData { content: PreviewContent::Image(image), .. }) =
            self.previews.get(&id)
        {
            let thumb = egui::Image::new(&image.texture)
                .fit_to_exact_size(egui::vec2(32.0, 32.0))
                .corner_radius(4.0);
            drop(ui.add_sized([36.0, 32.0], thumb));
        } else if let Some(icon) = self.icons.image.as_ref() {
            drop(ui.add_sized(
                [36.0, 32.0],
                egui::Image::new(icon).fit_to_exact_size(egui::vec2(16.0, 16.0)),
            ));
        } else {
            drop(ui.add_sized([36.0, 24.0], egui::Label::new("[img]")));
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "preview pane renders metadata, controls, and content states"
    )]
    pub(in crate::manager::app) fn render_preview(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        let _frame = frame.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            drop(ui.horizontal(|ui| {
                drop(ui.heading("Preview"));
            }));
            ui.add_space(4.0);
            drop(ui.separator());
            ui.add_space(4.0);

            let _preview = egui::ScrollArea::vertical()
                .id_salt("clip-preview")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let content_frame = egui::Frame::NONE.inner_margin(egui::Margin {
                        left: 4,
                        right: 10,
                        top: 2,
                        bottom: 4,
                    });
                    let _content = content_frame.show(ui, |ui| {
                        let Some(selected) = self.selected else {
                            drop(ui.label("No clip selected"));
                            return;
                        };

                        let Some(metadata) = self.clips.iter().find(|clip| clip.id == selected)
                        else {
                            drop(ui.label("No clip selected"));
                            return;
                        };
                        let metadata = metadata.clone();

                        let loaded = self.previews.get(&selected).cloned();
                        Self::render_preview_metadata(ui, &metadata, loaded.as_ref());
                        ui.add_space(6.0);
                        drop(ui.separator());
                        ui.add_space(6.0);

                        let editing_this =
                            self.edit_state.as_ref().is_some_and(|state| state.id == selected);
                        if editing_this {
                            drop(
                                ui.label(
                                    egui::RichText::new(
                                        "[EDITING] Ctrl+E: save & exit   Esc: cancel",
                                    )
                                    .strong(),
                                ),
                            );
                            ui.add_space(6.0);
                            if let Some(state) = self.edit_state.as_mut() {
                                let response = ui.add(
                                    egui::TextEdit::multiline(&mut state.buffer)
                                        .id(egui::Id::unique("clip_editor"))
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(14)
                                        .lock_focus(true)
                                        .code_editor(),
                                );
                                if state.focus_requested {
                                    response.request_focus();
                                    state.focus_requested = false;
                                }
                            }
                            return;
                        }

                        match loaded {
                            Some(PreviewData { content: PreviewContent::Text(text), .. }) => {
                                self.render_text_preview(ui, selected, &text);
                            }
                            Some(PreviewData { content: PreviewContent::Image(image), .. }) => {
                                let state =
                                    self.image_zoom.get_or_insert_with(ImageZoomState::default);
                                drop(ui.horizontal(|ui| {
                                    if ui.small_button("-").clicked() {
                                        state.scale = zoom_scale_for(*state, 1.0 / 1.25, 0.0);
                                    }
                                    drop(ui.label(format!("{:.0}%", state.scale * 100.0)));
                                    if ui.small_button("+").clicked() {
                                        state.scale = zoom_scale_for(*state, 1.25, 0.0);
                                    }
                                    if ui.small_button("Reset").clicked() {
                                        state.scale = 1.0;
                                    }
                                    drop(ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            drop(ui.small("Alt/Ctrl+scroll to zoom"));
                                        },
                                    ));
                                }));
                                ui.add_space(6.0);
                                render_zoomed_image_preview(ui, &image, state);
                            }
                            Some(PreviewData {
                                content: PreviewContent::Unavailable(err), ..
                            }) => {
                                drop(ui.colored_label(
                                    egui::Color32::RED,
                                    format!("Preview unavailable: {err}"),
                                ));
                            }
                            None => {
                                drop(ui.label("Loading preview..."));
                            }
                        }
                    });
                });
        });
    }

    pub(in crate::manager::app) fn render_preview_metadata(
        ui: &mut egui::Ui,
        metadata: &ClipEntryMetadata,
        loaded: Option<&PreviewData>,
    ) {
        let type_name = match metadata.mime.type_() {
            mime::TEXT => "Text",
            mime::IMAGE => "Image",
            _ => "Other",
        };
        let timestamp = metadata
            .timestamp
            .to_offset(UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
            .format(&Rfc3339)
            .unwrap_or_else(|_| metadata.timestamp.to_string());
        let size = match loaded {
            Some(PreviewData { content: PreviewContent::Unavailable(_), .. }) => {
                String::from("Unavailable")
            }
            Some(data) => humansize::format_size(data.size_bytes, humansize::BINARY),
            None => String::from("Loading..."),
        };
        let dimensions = match loaded {
            Some(PreviewData { image_dimensions: Some([width, height]), .. }) => {
                Some(format!("{width} x {height}"))
            }
            Some(_) if metadata.mime.type_() == mime::IMAGE => Some(String::from("Unavailable")),
            None if metadata.mime.type_() == mime::IMAGE => Some(String::from("Loading...")),
            Some(_) | None => None,
        };

        let _grid = egui::Grid::new("preview-metadata").num_columns(2).spacing([12.0, 4.0]).show(
            ui,
            |ui| {
                Self::render_metadata_row(ui, "ID", &metadata.id.to_string());
                Self::render_metadata_row(ui, "Type", type_name);
                Self::render_metadata_row(ui, "MIME", metadata.mime.as_ref());
                Self::render_metadata_row(ui, "Kind", metadata.kind.as_str());
                if let Some(snippet) = metadata.category.snippet() {
                    let source = match snippet.source_kind {
                        clipcat_base::SnippetSourceKind::Inline => "Snippet (inline)",
                        clipcat_base::SnippetSourceKind::File => "Snippet (file)",
                        clipcat_base::SnippetSourceKind::Directory => "Snippet (directory)",
                        clipcat_base::SnippetSourceKind::ManagedFile => "Snippet (managed)",
                        clipcat_base::SnippetSourceKind::Unknown => "Snippet",
                    };
                    Self::render_metadata_row(ui, "Source", source);
                    if !snippet.name.is_empty() {
                        Self::render_metadata_row(ui, "Name", &snippet.name);
                    }
                    if let Some(path) = &snippet.path {
                        Self::render_metadata_row(ui, "Path", &path.to_string_lossy());
                    }
                    Self::render_metadata_row(
                        ui,
                        "Writable",
                        if snippet.writable { "Yes" } else { "No (read-only)" },
                    );
                }
                if let Some(dimensions) = dimensions {
                    Self::render_metadata_row(ui, "Dimensions", &dimensions);
                }
                Self::render_metadata_row(ui, "Size", &size);
                Self::render_metadata_row(ui, "Time", &timestamp);
            },
        );
    }

    pub(in crate::manager::app) fn render_metadata_row(
        ui: &mut egui::Ui,
        label: &str,
        value: &str,
    ) {
        drop(ui.label(egui::RichText::new(label).strong()));
        drop(ui.add(egui::Label::new(value).wrap()));
        ui.end_row();
    }

    pub(in crate::manager::app) fn render_text_preview(
        &self,
        ui: &mut egui::Ui,
        selected: u64,
        text: &str,
    ) {
        let is_image_mime = self
            .clips
            .iter()
            .find(|clip| clip.id == selected)
            .is_some_and(|clip| clip.mime.type_() == mime::IMAGE);
        if text.is_empty() {
            if is_image_mime {
                drop(ui.label(
                    "(image content is empty/unavailable as text; preview decode failed or \
                     content missing)",
                ));
            } else {
                drop(ui.label("(empty)"));
            }
            return;
        }

        drop(ui.add(egui::Label::new(egui::RichText::new(text)).wrap().selectable(true)));
    }

    pub(in crate::manager::app) fn action_button(
        ui: &mut egui::Ui,
        icon: Option<&egui::TextureHandle>,
        label: &str,
        enabled: bool,
        strong: bool,
    ) -> egui::Response {
        let text =
            if strong { egui::RichText::new(label).strong() } else { egui::RichText::new(label) };
        let button = if let Some(icon) = icon {
            egui::Button::image_and_text(
                egui::Image::new(icon).fit_to_exact_size(egui::vec2(16.0, 16.0)),
                text,
            )
        } else {
            egui::Button::new(text)
        };
        ui.add_enabled(enabled, button)
    }

    pub(in crate::manager::app) fn render_actions(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
    ) {
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
        drop(ui.horizontal(|ui| {
            let editing = self.is_editing();
            let multi = self.is_multi_selecting();
            let selection_count = self.selection_count();
            let can_edit = !multi
                && self.selected_metadata().is_some_and(|metadata| {
                    metadata.mime.type_() == mime::TEXT
                        && metadata.category.snippet().is_none_or(|snippet| snippet.writable)
                });

            let delete_label = if multi { "Delete Selected" } else { "Delete" };
            let delete = Self::action_button(
                ui,
                self.icons.delete.as_ref(),
                delete_label,
                selection_count > 0,
                false,
            )
            .on_hover_text(if multi {
                "Delete selected clips (Del / Ctrl+D)"
            } else {
                "Delete selected clip (Del / Ctrl+D)"
            });
            if delete.clicked() {
                if editing {
                    self.cancel_edit();
                }
                self.delete_selected();
            }

            let save = Self::action_button(ui, self.icons.save.as_ref(), "Save As", !multi, false)
                .on_hover_text("Save selected clip to file (Ctrl+S)");
            if save.clicked() {
                self.save_selected();
            }

            let can_make_snippet =
                !multi && self.selected_metadata().is_some_and(|m| !m.category.is_snippet());
            let make_snippet = Self::action_button(
                ui,
                self.icons.make_snippet.as_ref(),
                "Make Snippet",
                can_make_snippet,
                false,
            )
            .on_hover_text("Persist selected clip as a managed snippet on the daemon");
            if make_snippet.clicked() {
                self.promote_selected_to_snippet(ctx);
            }

            let edit_label = if editing { "Done" } else { "Edit" };
            let edit_hint = if editing {
                "Save changes and exit edit mode (Ctrl+E)"
            } else {
                "Edit selected text clip (Ctrl+E)"
            };
            let edit = Self::action_button(
                ui,
                self.icons.edit.as_ref(),
                edit_label,
                (can_edit || editing) && !multi,
                false,
            )
            .on_hover_text(edit_hint);
            if edit.clicked() {
                self.toggle_edit(ctx);
            }

            let can_combine = self.can_combine_selection();
            let combine = Self::action_button(ui, None, "Combine", can_combine, false)
                .on_hover_text(if selection_count >= 2 && !can_combine {
                    "Only text clips can be combined"
                } else {
                    "Combine selected text clips into one clip (Ctrl+K)"
                });
            if combine.clicked() {
                self.combine_selected();
            }
            drop(
                ui.checkbox(&mut self.reverse_combine, "Reverse")
                    .on_hover_text("Reverse selected clip order when combining"),
            );

            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let promote = Self::action_button(
                    ui,
                    self.icons.promote.as_ref(),
                    "Promote",
                    !editing && !multi,
                    true,
                )
                .on_hover_text("Promote selected clip to clipboard (Enter)");
                if promote.clicked() && self.promote_selected() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if multi {
                    drop(ui.small(format!("{selection_count} selected")));
                }
            }));
        }));
    }

    pub(in crate::manager::app) fn render_help(&mut self, ctx: &egui::Context) {
        if !self.show_help {
            return;
        }
        let mut open = self.show_help;
        let _window = egui::Window::new("Keyboard Shortcuts")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let _grid = egui::Grid::new("help-shortcuts")
                    .num_columns(2)
                    .spacing([20.0, 6.0])
                    .show(ui, |ui| {
                        for (key, action) in [
                            ("Enter", "Promote selected clip"),
                            ("Ctrl+scroll / Alt+scroll", "Zoom image preview"),
                            ("Ctrl+E / i", "Edit text clip / save & exit edit"),
                            ("Esc", "Cancel edit/selection, or close manager"),
                            ("Ctrl+W / q", "Close manager"),
                            ("Ctrl+S", "Save selected clip as file"),
                            ("Del / Ctrl+D / x", "Delete selected clip(s)"),
                            ("Ctrl+R / F5", "Refresh clips"),
                            ("Ctrl+F / /", "Focus search"),
                            ("j / k / ↑ / ↓ / Ctrl+N / Ctrl+P", "Move selection"),
                            ("Shift+J/K / Shift+↑/↓", "Extend multi-selection"),
                            ("Space / Ctrl+Click", "Toggle clip selection"),
                            ("Shift+Click", "Select range"),
                            ("Ctrl+A", "Select all visible clips"),
                            ("Ctrl+K", "Combine selected text clips"),
                            ("PageDown / PageUp / Ctrl+U", "Move selection by page"),
                            ("g / G / Home / End", "Jump to first / last"),
                            ("F1 / ?", "Toggle this help"),
                        ] {
                            drop(ui.label(egui::RichText::new(key).strong()));
                            drop(ui.label(action));
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
                drop(ui.small("Tip: hover buttons to see shortcuts."));
            });
        self.show_help = open;
    }
}
