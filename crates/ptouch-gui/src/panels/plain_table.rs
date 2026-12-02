// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Huang Rui <vowstar@gmail.com>

//! Table import for plain labels (Normal mode).
//!
//! Each row of the table is one label and each column one text line. The
//! labels are laid out as ordinary text elements, so the preview and the Print
//! button work as for any hand-made label.

use log::info;

use ptouch_render::cable::{self, LabelSeparator};

use super::cables::pick_table_text;
use crate::state::AppState;

/// Render the table section of the sidebar.
pub fn show_plain_table(ui: &mut egui::Ui, state: &mut AppState) {
    ui.heading("Tabla");
    ui.add_space(4.0);
    ui.label("Cada fila es una etiqueta y cada columna una línea (hasta 3).");

    ui.label("Entre etiquetas:");
    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut state.plain_table.separator,
            LabelSeparator::Cut,
            "Corte real",
        )
        .on_hover_text("La impresora corta entre una etiqueta y la siguiente");
        ui.selectable_value(
            &mut state.plain_table.separator,
            LabelSeparator::Mark,
            "Marca de corte",
        )
        .on_hover_text("Se imprime una línea punteada para cortar a mano");
    });

    ui.checkbox(
        &mut state.plain_table.header,
        "La primera fila es encabezado",
    );
    ui.add(
        egui::TextEdit::multiline(&mut state.plain_table.table)
            .desired_rows(6)
            .desired_width(f32::INFINITY)
            .hint_text("nombre0\taddr"),
    );

    let parsed = cable::parse_label_table(&state.plain_table.table, state.plain_table.header);
    if !state.plain_table.table.trim().is_empty() {
        match &parsed {
            Ok(labels) => {
                ui.label(format!("{} etiquetas", labels.len()));
            }
            Err(err) => {
                ui.colored_label(ui.visuals().error_fg_color, err.to_string());
            }
        }
    }

    ui.horizontal(|ui| {
        if ui.button("Abrir Excel…").clicked() {
            match pick_table_text() {
                Ok(Some(text)) => state.plain_table.table = text,
                Ok(None) => {}
                Err(err) => state.status_message = err,
            }
        }
        if ui
            .add_enabled(parsed.is_ok(), egui::Button::new("Generar etiquetas"))
            .clicked()
        {
            generate(state);
        }
    });
}

/// Replace the element list with one text label per table row.
fn generate(state: &mut AppState) {
    let labels = match cable::parse_label_table(&state.plain_table.table, state.plain_table.header)
    {
        Ok(labels) => labels,
        Err(err) => {
            state.status_message = err.to_string();
            return;
        }
    };
    match cable::plain_label_elements(&labels, state.plain_table.separator) {
        Ok(elements) => {
            state.elements = elements;
            state.selected_element = None;
            state.mark_dirty();
            state.status_message = format!("Generadas {} etiqueta(s)", labels.len());
            info!("{}", state.status_message);
        }
        Err(err) => state.status_message = err.to_string(),
    }
}
