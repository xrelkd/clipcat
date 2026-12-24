use clipcat_base::ClipEntryMetadata;
use eframe::egui;

use crate::manager::app::ManagerApp;

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "keyboard action flags are independent and kept explicit"
)]
pub(super) struct InputAction {
    close: bool,
    force_close: bool,
    enter: bool,
    refresh: bool,
    focus_search: bool,
    delete: bool,
    save: bool,
    edit_toggle: bool,
    toggle_zoom: bool,
    toggle_help: bool,
    toggle_select: bool,
    select_all: bool,
    combine: bool,
    delta: isize,
    range_delta: isize,
    jump_first: bool,
    jump_last: bool,
}

impl ManagerApp {
    #[expect(clippy::too_many_lines, reason = "keyboard dispatcher keeps input behavior explicit")]
    pub(super) fn handle_input(
        &mut self,
        ctx: &egui::Context,
        filtered: &[ClipEntryMetadata],
    ) -> bool {
        let editing = self.is_editing();
        let action = Self::read_input_action(ctx, editing);

        if action.toggle_zoom {
            self.toggle_image_zoom(ctx);
            return false;
        }
        if action.close {
            if self.image_zoom.is_some() {
                self.image_zoom = None;
                return false;
            }
            if self.show_help {
                self.show_help = false;
                return false;
            }
            if self.is_multi_selecting() {
                self.clear_multi_selection();
                return false;
            }
            if editing {
                self.cancel_edit();
                return false;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if action.toggle_help {
            self.show_help = !self.show_help;
        }
        if action.edit_toggle {
            self.toggle_edit(ctx);
            return false;
        }

        if action.focus_search {
            if editing {
                self.cancel_edit();
            }
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("search_box")));
        }
        if action.refresh {
            if editing {
                self.cancel_edit();
            }
            self.refresh();
            return false;
        }

        if action.select_all {
            if editing {
                self.cancel_edit();
            }
            self.select_all(filtered);
        }
        if action.toggle_select
            && let Some(id) = self.selected
        {
            self.toggle_selected(id);
        }
        if action.combine {
            if editing {
                self.cancel_edit();
            }
            self.combine_selected();
        }

        if action.delta != 0 {
            if editing {
                self.cancel_edit();
            }
            self.move_selection(filtered, action.delta);
            self.scroll_to_selected = true;
        }
        if action.range_delta != 0 {
            if editing {
                self.cancel_edit();
            }
            self.extend_selection(action.range_delta, filtered);
            self.scroll_to_selected = true;
        }
        if action.jump_first {
            if editing {
                self.cancel_edit();
            }
            self.select_index(filtered, 0);
            self.scroll_to_selected = true;
        }
        if action.jump_last && !filtered.is_empty() {
            if editing {
                self.cancel_edit();
            }
            self.select_index(filtered, filtered.len().saturating_sub(1));
            self.scroll_to_selected = true;
        }

        if action.delete {
            if editing {
                self.cancel_edit();
            }
            self.delete_selected();
        }
        if action.save {
            self.save_selected();
        }
        if action.force_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if action.enter && self.promote_selected() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        false
    }

    pub(super) fn read_input_action(ctx: &egui::Context, editing: bool) -> InputAction {
        let wants_keyboard = ctx.egui_wants_keyboard_input();
        let mut action = InputAction::default();
        ctx.input(|input| {
            for event in &input.events {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = event else {
                    continue;
                };
                let ctrl_or_cmd = modifiers.ctrl || modifiers.command;
                let no_ctrl_or_alt = !ctrl_or_cmd && !modifiers.alt;
                let plain = no_ctrl_or_alt && !modifiers.shift;
                let can_vim = plain && !wants_keyboard && !editing;
                let can_vim_shift =
                    no_ctrl_or_alt && modifiers.shift && !wants_keyboard && !editing;
                match key {
                    egui::Key::Escape => action.close = true,
                    egui::Key::W if ctrl_or_cmd => action.force_close = true,
                    egui::Key::Q if can_vim => action.close = true,
                    egui::Key::Enter if modifiers.alt && !ctrl_or_cmd => action.toggle_zoom = true,
                    egui::Key::Enter if plain => action.enter = true,
                    egui::Key::ArrowDown | egui::Key::J if plain => action.delta += 1,
                    egui::Key::ArrowUp | egui::Key::K if plain => action.delta -= 1,
                    egui::Key::ArrowDown | egui::Key::J if can_vim_shift => action.range_delta += 1,
                    egui::Key::ArrowUp | egui::Key::K if can_vim_shift => action.range_delta -= 1,
                    egui::Key::Space if can_vim => action.toggle_select = true,
                    egui::Key::A if ctrl_or_cmd => action.select_all = true,
                    egui::Key::K if ctrl_or_cmd => action.combine = true,
                    egui::Key::N if ctrl_or_cmd => action.delta += 1,
                    egui::Key::P if ctrl_or_cmd => action.delta -= 1,
                    egui::Key::U if ctrl_or_cmd => action.delta -= 10,
                    egui::Key::PageDown => action.delta += 10,
                    egui::Key::PageUp => action.delta -= 10,
                    egui::Key::Home => action.jump_first = true,
                    egui::Key::End => action.jump_last = true,
                    egui::Key::G if can_vim_shift => action.jump_last = true,
                    egui::Key::G if can_vim => action.jump_first = true,
                    egui::Key::Delete if plain => action.delete = true,
                    egui::Key::D if ctrl_or_cmd => action.delete = true,
                    egui::Key::X if can_vim => action.delete = true,
                    egui::Key::S if ctrl_or_cmd => action.save = true,
                    egui::Key::E if ctrl_or_cmd => action.edit_toggle = true,
                    egui::Key::I if can_vim => action.edit_toggle = true,
                    egui::Key::R if ctrl_or_cmd => action.refresh = true,
                    egui::Key::F5 => action.refresh = true,
                    egui::Key::F if ctrl_or_cmd => action.focus_search = true,
                    egui::Key::Slash if can_vim && !modifiers.shift => action.focus_search = true,
                    egui::Key::Slash if can_vim_shift => action.toggle_help = true,
                    egui::Key::F1 => action.toggle_help = true,
                    _ => {}
                }
            }
        });

        if wants_keyboard {
            action.delete = false;
            action.delta = 0;
            action.range_delta = 0;
            action.jump_first = false;
            action.jump_last = false;
            action.toggle_select = false;
            action.select_all = false;
            action.combine = false;
        }

        if editing {
            action.delete = false;
            action.delta = 0;
            action.range_delta = 0;
            action.jump_first = false;
            action.jump_last = false;
            action.enter = false;
            action.save = false;
            action.toggle_select = false;
            action.select_all = false;
            action.combine = false;
        }

        action
    }
}
