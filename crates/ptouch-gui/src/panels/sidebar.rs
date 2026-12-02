// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Huang Rui <vowstar@gmail.com>

//! Left sidebar panel: printer info, tape selection, and element list.

use log::info;

use ptouch_core::protocol::PrintQuality;
use ptouch_core::tape;

use super::{cables, plain_table};
use crate::state::{AppMode, AppState, PrinterCommand};

/// Render the left sidebar.
pub fn show_sidebar(ui: &mut egui::Ui, state: &mut AppState) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        show_mode_section(ui, state);
        ui.separator();
        show_printer_section(ui, state);
        ui.separator();
        show_tape_section(ui, state);
        ui.separator();
        match state.mode {
            AppMode::Normal => plain_table::show_plain_table(ui, state),
            AppMode::Cable => cables::show_cables(ui, state),
        }
        ui.separator();
        show_print_options(ui, state);
        ui.separator();
        show_mirror_section(ui, state);
        ui.separator();
        show_elements_section(ui, state);
    });
}

/// Normal / cable mode selector. Switching keeps the current elements.
fn show_mode_section(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Modo");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.mode, AppMode::Normal, "Normal");
        ui.selectable_value(&mut state.mode, AppMode::Cable, "Cable");
    });
    match state.mode {
        AppMode::Normal => {
            ui.label("Etiquetas libres o desde una tabla.");
        }
        AppMode::Cable => {
            ui.label("Banderas y envolventes para cables.");
        }
    }
}

/// Printer connection section.
fn show_printer_section(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Printer");
    ui.add_space(4.0);

    let old_target = state.printer_target.clone();
    ui.add_enabled_ui(!state.is_printer_busy(), |ui| {
        egui::ComboBox::from_label("Connection")
            .selected_text(state.printer_target.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut state.printer_target,
                    crate::state::PrinterTarget::Usb,
                    "USB (automatic)",
                );
                for target in &state.bluetooth_targets {
                    ui.selectable_value(&mut state.printer_target, target.clone(), target.label());
                }
            });
    });
    if state.printer_target != old_target {
        state.printer_connected = false;
        state.printer_model = None;
        state.printer_status = Some("Connecting...".to_string());
        state.connecting = true;
        state.auto_cut = !state.printer_target.is_bluetooth();
        if let Some(ref tx) = state.printer_cmd_tx {
            let _ = tx.send(PrinterCommand::Poll(state.printer_target.clone()));
        }
    }

    let model_text = state.printer_model.as_deref().unwrap_or("Not connected");
    ui.label(format!("Model: {}", model_text));

    let status_text = state.printer_status.as_deref().unwrap_or("Scanning...");
    ui.label(format!("Status: {}", status_text));

    ui.add_space(4.0);
    if ui
        .add_enabled(!state.is_printer_busy(), egui::Button::new("Refresh"))
        .clicked()
        && let Some(ref tx) = state.printer_cmd_tx
    {
        state.connecting = true;
        let _ = tx.send(PrinterCommand::Poll(state.printer_target.clone()));
        let _ = tx.send(PrinterCommand::DiscoverBluetooth);
        info!("Manual printer refresh requested");
    }
}

/// Tape width selection section.
fn show_tape_section(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Tape");
    ui.add_space(4.0);

    let tapes = tape::supported_tapes(state.printer_dpi);
    let current_label = format!("{} mm ({} px)", state.tape_width_mm, state.tape_width_px);

    ui.add_enabled_ui(!state.printer_target.is_bluetooth(), |ui| {
        egui::ComboBox::from_label("Width")
            .selected_text(&current_label)
            .show_ui(ui, |ui| {
                for t in tapes {
                    let label = format!("{} mm ({} px)", t.width_mm, t.pixels);
                    if ui
                        .selectable_value(&mut state.tape_width_mm, t.width_mm, &label)
                        .clicked()
                    {
                        state.update_tape_pixels();
                        state.mark_dirty();
                        info!("Tape changed: {} mm", t.width_mm);
                    }
                }
            });
    });
}

/// Print options: auto-cut toggle and quality selection.
fn show_print_options(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Print Options");
    ui.add_space(4.0);
    ui.add_enabled_ui(!state.printer_target.is_bluetooth(), |ui| {
        ui.horizontal(|ui| {
            let label = if state.auto_cut { "Auto cut" } else { "No cut" };
            ui.label(label);
            ui.add(crate::widgets::toggle(&mut state.auto_cut));
        })
    });
    if state.printer_target.is_bluetooth() {
        ui.label("Manual cutter");
    }

    if state.printer_quality_modes {
        let quality_label = |q: PrintQuality| match q {
            PrintQuality::Standard => "Standard",
            PrintQuality::HighRes => "High resolution",
            PrintQuality::Draft => "Draft (high speed)",
        };
        egui::ComboBox::from_label("Quality")
            .selected_text(quality_label(state.print_quality))
            .show_ui(ui, |ui| {
                for q in [
                    PrintQuality::Standard,
                    PrintQuality::HighRes,
                    PrintQuality::Draft,
                ] {
                    ui.selectable_value(&mut state.print_quality, q, quality_label(q));
                }
            });
    }
}

/// Whole-label mirror section: flip the entire composed label.
///
/// This applies once after all elements are composed and is separate from the
/// per-element flip on the properties panel.
fn show_mirror_section(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Mirror");
    ui.add_space(4.0);

    if ui
        .checkbox(&mut state.overall_flip_h, "Flip horizontal (left-right)")
        .changed()
    {
        state.mark_dirty();
        info!("Whole-label horizontal flip: {}", state.overall_flip_h);
    }
    if ui
        .checkbox(&mut state.overall_flip_v, "Flip vertical (top-bottom)")
        .changed()
    {
        state.mark_dirty();
        info!("Whole-label vertical flip: {}", state.overall_flip_v);
    }
}

/// Element list section with reorder and delete controls.
fn show_elements_section(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Elements");
    ui.add_space(4.0);

    if state.elements.is_empty() {
        ui.label("(no elements)");
        return;
    }

    let mut action: Option<ElementAction> = None;

    for (idx, element) in state.elements.iter().enumerate() {
        let is_selected = state.selected_element == Some(idx);
        let label = format!("{}. {}", idx + 1, element.display_name());

        ui.horizontal(|ui| {
            if ui.selectable_label(is_selected, &label).clicked() {
                state.selected_element = Some(idx);
            }
        });
    }

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        let has_selection = state.selected_element.is_some();

        if ui
            .add_enabled(
                has_selection && state.selected_element.unwrap_or(0) > 0,
                egui::Button::new("Up"),
            )
            .clicked()
            && let Some(idx) = state.selected_element
        {
            action = Some(ElementAction::MoveUp(idx));
        }

        if ui
            .add_enabled(
                has_selection
                    && state
                        .selected_element
                        .map(|i| i + 1 < state.elements.len())
                        .unwrap_or(false),
                egui::Button::new("Down"),
            )
            .clicked()
            && let Some(idx) = state.selected_element
        {
            action = Some(ElementAction::MoveDown(idx));
        }

        if ui
            .add_enabled(has_selection, egui::Button::new("Delete"))
            .clicked()
            && let Some(idx) = state.selected_element
        {
            action = Some(ElementAction::Delete(idx));
        }
    });

    // Apply deferred action
    if let Some(act) = action {
        match act {
            ElementAction::MoveUp(idx) => {
                if idx > 0 {
                    state.elements.swap(idx, idx - 1);
                    state.selected_element = Some(idx - 1);
                    state.mark_dirty();
                }
            }
            ElementAction::MoveDown(idx) => {
                if idx + 1 < state.elements.len() {
                    state.elements.swap(idx, idx + 1);
                    state.selected_element = Some(idx + 1);
                    state.mark_dirty();
                }
            }
            ElementAction::Delete(idx) => {
                state.elements.remove(idx);
                state.validate_selection();
                state.mark_dirty();
            }
        }
    }
}

/// Deferred actions for element list manipulation.
enum ElementAction {
    MoveUp(usize),
    MoveDown(usize),
    Delete(usize),
}
