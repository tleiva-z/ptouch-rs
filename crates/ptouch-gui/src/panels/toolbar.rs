// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Huang Rui <vowstar@gmail.com>

//! Top toolbar panel with element addition and action buttons.

use std::path::PathBuf;

use log::{error, info};

use ptouch_render::document::{self, LabelDocument};
use ptouch_render::raster;
use ptouch_render::text::{TextAlign, TextRenderer};

use ptouch_core::protocol::LeadingFeed;

use crate::state::{AppMode, AppState, LabelElement, PrinterCommand};

/// Render the top toolbar.
pub fn show_toolbar(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal(|ui| {
        // -- Element addition buttons --
        if ui.button("Add Text").clicked() {
            state.elements.push(LabelElement::Text {
                content: "Label".to_string(),
                font_size: None,
                align: TextAlign::Left,
                rotation: 0.0,
                flip_h: false,
                flip_v: false,
            });
            state.selected_element = Some(state.elements.len() - 1);
            state.mark_dirty();
            info!("Added text element");
        }

        if ui.button("Add Image").clicked()
            && let Some(path) = crate::widgets::image_file_dialog().pick_file()
        {
            // Read the original source bytes so the image is embedded in the
            // label and stays self-contained when saved to a layout file.
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let element = LabelElement::image_from_bytes(Some(path.clone()), bytes);
                    // Reject files that do not decode, so a saved layout can
                    // always be reopened.
                    if matches!(element, LabelElement::Image { bitmap: None, .. }) {
                        error!("Unsupported or corrupt image: {}", path.display());
                        state.status_message = format!("Image load error: {}", path.display());
                    } else {
                        info!("Loaded image: {}", path.display());
                        state.elements.push(element);
                        state.selected_element = Some(state.elements.len() - 1);
                        state.mark_dirty();
                    }
                }
                Err(e) => {
                    error!("Failed to read image: {}", e);
                    state.status_message = format!("Image read error: {}", e);
                }
            }
        }

        if ui
            .button("Marca de corte")
            .on_hover_text("Línea punteada impresa para cortar a mano")
            .clicked()
        {
            state.elements.push(LabelElement::CutMark);
            state.selected_element = Some(state.elements.len() - 1);
            state.mark_dirty();
            info!("Added cut mark");
        }

        if ui
            .button("Cortar")
            .on_hover_text("La impresora corta en este punto")
            .clicked()
        {
            state.elements.push(LabelElement::Cut);
            state.selected_element = Some(state.elements.len() - 1);
            state.mark_dirty();
            info!("Added cut element");
        }

        if ui.button("Padding").clicked() {
            state.elements.push(LabelElement::Padding { pixels: 20 });
            state.selected_element = Some(state.elements.len() - 1);
            state.mark_dirty();
            info!("Added padding element");
        }

        ui.separator();

        // -- Action buttons --
        let connected = state.printer_connected;
        let busy = state.is_printer_busy();
        let has_bitmap = state.preview_bitmap.is_some() && !state.needs_rerender;

        if ui
            .add_enabled(connected && !busy && has_bitmap, egui::Button::new("Print"))
            .clicked()
        {
            let chain_print = !state.auto_cut;
            let auto_cut = state.auto_cut;
            match print_job(state) {
                Ok(job) => {
                    let count = job.pages.len();
                    if let Some(ref tx) = state.printer_cmd_tx {
                        let _ = tx.send(PrinterCommand::Print {
                            pages: job.pages,
                            chain_print,
                            auto_cut,
                            cut_between: job.cut_between,
                            leading: job.leading,
                            quality: state.print_quality,
                            target: state.printer_target.clone(),
                        });
                        state.operation_in_progress = true;
                        state.status_message = match (job.warning, count) {
                            (Some(warning), _) => format!("Imprimiendo... {warning}"),
                            (None, count) if count > 1 => {
                                format!("Imprimiendo {count} etiquetas...")
                            }
                            (None, _) => "Printing...".to_string(),
                        };
                    }
                }
                Err(err) => {
                    error!("Print render failed: {err}");
                    state.status_message = err;
                }
            }
        }

        if ui
            .add_enabled(
                connected && !busy && !state.printer_target.is_bluetooth(),
                egui::Button::new("Feed & Cut"),
            )
            .clicked()
            && let Some(ref tx) = state.printer_cmd_tx
        {
            let _ = tx.send(PrinterCommand::FeedAndCut(state.printer_target.clone()));
            state.operation_in_progress = true;
            state.status_message = "Feeding & cutting...".to_string();
        }

        if ui.button("Export Image").clicked() {
            do_export_image(state);
        }

        ui.separator();

        if ui.button("Save Layout").clicked() {
            do_save_layout(state);
        }

        if ui.button("Open Layout").clicked() {
            do_open_layout(state);
        }
    });
}

/// Longest page that printed reliably on the PT-D600. Longer labels were cut
/// short, so the toolbar warns about them.
const LONG_LABEL_MM: f64 = 73.0;

/// A rendered print job and the settings that go with the current mode.
struct PrintJob {
    /// One raster per page.
    pages: Vec<Vec<Vec<u8>>>,
    /// Eject and cut after every page.
    cut_between: bool,
    /// Blank tape fed before the raster.
    leading: LeadingFeed,
    /// Note about the job, shown with the status message.
    warning: Option<String>,
}

/// Render the print job for the current mode.
///
/// A [`LabelElement::Cut`] always starts a new page and is not printed.
/// - **Normal:** a `CutMark` stays on the tape as a dashed line. One page is a
///   plain job with the default leading feed; several pages cut between each.
/// - **Cable:** with automatic cutting each `CutMark` is also a page break and
///   the dashed line is not printed. The spacing is already in the label, so no
///   leading feed is added.
fn print_job(state: &AppState) -> Result<PrintJob, String> {
    let cable = state.mode == AppMode::Cable;
    let split_on_mark = cable && state.cable.cut_between;
    let slices = document::split_pages(&state.elements, split_on_mark);
    if slices.is_empty() {
        return Err("No hay etiquetas para imprimir".to_string());
    }
    let mut renderer = TextRenderer::new();
    let mut pages = Vec::with_capacity(slices.len());
    let mut longest_px = 0;
    for elements in slices {
        let Some(bitmap) = document::render_elements(
            elements,
            state.tape_width_px,
            &state.font_name,
            state.font_margin,
            &mut renderer,
        )
        .map_err(|err| err.to_string())?
        else {
            continue;
        };
        let bitmap = bitmap.mirrored(state.overall_flip_h, state.overall_flip_v);
        longest_px = longest_px.max(bitmap.width());
        pages.push(raster::bitmap_to_raster_lines(
            &bitmap,
            state.printer_max_px,
        ));
    }
    if pages.is_empty() {
        return Err("No hay etiquetas para imprimir".to_string());
    }

    let several = pages.len() > 1;
    let (cut_between, leading) = if cable {
        (state.cable.cut_between || several, LeadingFeed::Dots(None))
    } else {
        (several, LeadingFeed::Minimum)
    };
    let longest_mm = f64::from(longest_px) / f64::from(state.printer_dpi.max(1)) * 25.4;
    let warning = (!cable && longest_mm > LONG_LABEL_MM).then(|| {
        format!(
            "Una tira mide {longest_mm:.0} mm y puede salir cortada. \
             Usa Cortar para partirla, una fuente menor o un texto más corto."
        )
    });
    Ok(PrintJob {
        pages,
        cut_between,
        leading,
        warning,
    })
}

/// Save the current design to a `.ptl` layout file (TOML with embedded images).
fn do_save_layout(state: &mut AppState) {
    if state.elements.is_empty() {
        state.status_message = "Nothing to save".to_string();
        return;
    }

    let document = LabelDocument {
        version: ptouch_render::document::DOCUMENT_VERSION,
        tape_width_mm: state.tape_width_mm,
        dpi: state.printer_dpi,
        font_name: state.font_name.clone(),
        font_margin: state.font_margin,
        flip_h: state.overall_flip_h,
        flip_v: state.overall_flip_v,
        elements: state.elements.clone(),
    };

    let text = match document.to_toml_string() {
        Ok(text) => text,
        Err(e) => {
            state.status_message = format!("Save error: {}", e);
            error!("Layout serialize error: {}", e);
            return;
        }
    };

    if let Some(path) = crate::widgets::layout_file_dialog()
        .set_file_name("label.ptl")
        .save_file()
    {
        let save_path: PathBuf = if path.extension().is_none() {
            path.with_extension("ptl")
        } else {
            path
        };
        match std::fs::write(&save_path, text) {
            Ok(()) => {
                state.status_message = format!("Saved to {}", save_path.display());
                info!("Saved layout: {}", save_path.display());
            }
            Err(e) => {
                state.status_message = format!("Save error: {}", e);
                error!("Layout write error: {}", e);
            }
        }
    }
}

/// Open a `.ptl` layout file, replacing the current design.
fn do_open_layout(state: &mut AppState) {
    let Some(path) = crate::widgets::layout_file_dialog().pick_file() else {
        return;
    };

    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            state.status_message = format!("Open error: {}", e);
            error!("Layout read error: {}", e);
            return;
        }
    };

    match LabelDocument::from_toml_str(&text) {
        Ok(document) => {
            apply_layout(state, document);
            state.status_message = format!("Opened {}", path.display());
            info!("Opened layout: {}", path.display());
        }
        Err(e) => {
            state.status_message = format!("Open error: {}", e);
            error!("Layout parse error: {}", e);
        }
    }
}

fn apply_layout(state: &mut AppState, document: LabelDocument) {
    if !state.printer_target.is_bluetooth() {
        state.tape_width_mm = document.tape_width_mm;
        state.update_tape_pixels();
    }
    state.font_name = document.font_name;
    state.font_margin = document.font_margin;
    state.overall_flip_h = document.flip_h;
    state.overall_flip_v = document.flip_v;
    state.elements = document.elements;
    state.selected_element = None;
    state.mark_dirty();
}

/// Export the current label preview as an image file.
fn do_export_image(state: &mut AppState) {
    let bitmap = match state.preview_bitmap {
        Some(ref bmp) => bmp,
        None => {
            state.status_message = "Nothing to export".to_string();
            return;
        }
    };

    if let Some(path) = rfd::FileDialog::new()
        .add_filter("PNG", &["png"])
        .add_filter("JPEG", &["jpg", "jpeg"])
        .add_filter("BMP", &["bmp"])
        .add_filter("GIF", &["gif"])
        .add_filter("TIFF", &["tiff", "tif"])
        .add_filter("WebP", &["webp"])
        .set_file_name("label.png")
        .save_file()
    {
        let save_path: PathBuf = if path.extension().is_none() {
            path.with_extension("png")
        } else {
            path
        };
        match bitmap.save(&save_path) {
            Ok(()) => {
                state.status_message = format!("Saved to {}", save_path.display());
                info!("Exported image: {}", save_path.display());
            }
            Err(e) => {
                state.status_message = format!("Save error: {}", e);
                error!("Image save error: {}", e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PrinterTarget;
    use ptouch_render::text::TextRenderer;

    fn layout(tape_width_mm: u8) -> LabelDocument {
        let document = LabelDocument {
            version: ptouch_render::document::DOCUMENT_VERSION,
            tape_width_mm,
            dpi: 180,
            font_name: "DejaVuSans".into(),
            font_margin: 0,
            flip_h: false,
            flip_v: false,
            elements: vec![LabelElement::CutMark],
        };
        LabelDocument::from_toml_str(&document.to_toml_string().unwrap()).unwrap()
    }

    #[test]
    fn opening_layout_keeps_bluetooth_tape_geometry() {
        for width in [12, 24] {
            let mut state = AppState {
                printer_target: PrinterTarget::Bluetooth {
                    name: "PT-P300BT".into(),
                    address: "AA:BB:CC:DD:EE:FF".into(),
                },
                printer_connected: true,
                printer_max_px: 128,
                tape_width_mm: 12,
                tape_width_px: 64,
                ..AppState::default()
            };
            apply_layout(&mut state, layout(width));
            assert_eq!((state.tape_width_mm, state.tape_width_px), (12, 64));
            let bitmap = ptouch_render::document::render_elements(
                &state.elements,
                state.tape_width_px,
                &state.font_name,
                state.font_margin,
                &mut TextRenderer::new(),
            )
            .unwrap()
            .unwrap();
            let lines = raster::bitmap_to_raster_lines(&bitmap, state.printer_max_px);
            assert!(
                lines
                    .iter()
                    .all(|line| line[..4].iter().chain(&line[12..]).all(|&byte| byte == 0))
            );
        }
    }

    fn blank(pixels: u32) -> LabelElement {
        LabelElement::Padding { pixels }
    }

    fn state_with(mode: AppMode, elements: Vec<LabelElement>) -> AppState {
        AppState {
            mode,
            elements,
            printer_max_px: 128,
            tape_width_px: 76,
            ..AppState::default()
        }
    }

    #[test]
    fn normal_label_prints_as_one_plain_job() {
        // A dashed mark is only drawn in Normal mode, it never splits the job.
        let state = state_with(AppMode::Normal, vec![blank(10), LabelElement::CutMark]);
        let job = print_job(&state).unwrap();
        assert_eq!(job.pages.len(), 1);
        assert_eq!(job.pages[0].len(), 19);
        assert!(!job.cut_between);
        assert_eq!(job.leading, LeadingFeed::Minimum);
        assert!(job.warning.is_none());
    }

    #[test]
    fn normal_cut_splits_pages_and_cuts_between_them() {
        let state = state_with(
            AppMode::Normal,
            vec![blank(10), LabelElement::Cut, blank(6)],
        );
        let job = print_job(&state).unwrap();
        assert_eq!(job.pages.len(), 2);
        assert_eq!(job.pages[0].len(), 10);
        assert_eq!(job.pages[1].len(), 6);
        assert!(job.cut_between);
        assert_eq!(job.leading, LeadingFeed::Minimum);
    }

    #[test]
    fn normal_cut_at_the_end_is_not_an_extra_page() {
        let state = state_with(AppMode::Normal, vec![blank(10), LabelElement::Cut]);
        let job = print_job(&state).unwrap();
        assert_eq!(job.pages.len(), 1);
        assert!(!job.cut_between);
    }

    #[test]
    fn cable_mark_splits_pages_and_keeps_its_own_spacing() {
        let state = state_with(
            AppMode::Cable,
            vec![blank(10), LabelElement::CutMark, blank(6)],
        );
        let job = print_job(&state).unwrap();
        assert_eq!(job.pages.len(), 2);
        assert!(job.cut_between);
        assert_eq!(job.leading, LeadingFeed::Dots(None));
        assert!(job.warning.is_none());
    }

    #[test]
    fn cable_without_auto_cut_keeps_the_dashed_mark() {
        let mut state = state_with(
            AppMode::Cable,
            vec![blank(10), LabelElement::CutMark, blank(6)],
        );
        state.cable.cut_between = false;
        let job = print_job(&state).unwrap();
        assert_eq!(job.pages.len(), 1);
        assert_eq!(job.pages[0].len(), 25);
        assert!(!job.cut_between);
    }

    #[test]
    fn long_normal_label_warns() {
        // 600 px at 180 dpi is about 85 mm.
        let state = state_with(AppMode::Normal, vec![blank(600)]);
        let job = print_job(&state).unwrap();
        assert!(job.warning.unwrap().contains("85 mm"));
    }

    #[test]
    fn empty_label_is_an_error() {
        assert!(print_job(&state_with(AppMode::Normal, vec![])).is_err());
        assert!(print_job(&state_with(AppMode::Normal, vec![LabelElement::Cut])).is_err());
    }

    #[test]
    fn opening_usb_layout_uses_saved_tape_width() {
        let mut state = AppState {
            tape_width_mm: 24,
            tape_width_px: 128,
            ..AppState::default()
        };
        apply_layout(&mut state, layout(12));
        assert_eq!((state.tape_width_mm, state.tape_width_px), (12, 76));
    }
}
