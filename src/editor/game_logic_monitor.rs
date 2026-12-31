//! Read-only, editor-only view of the active mission run.
use super::*;
use crate::game_course::logic::Kind;
use std::collections::BTreeSet;

fn detail(kind: &Kind, entry: &crate::game_course::logic::TraceEntry) -> String {
    use Kind::*;
    match kind {
        Interact { prompt, .. } => prompt.clone(),
        Enter { .. } => "Player entered".to_owned(),
        Begin => "Gameplay started".to_owned(),
        Timer { seconds } => format!("{seconds:.1} s elapsed"),
        Set { flag, value } => format!("{flag} = {value}"),
        Branch { flag } => format!("{flag} = {}", entry.branch.unwrap_or(false)),
        Add { points } => format!("{points:+}  /  Score {}", entry.score),
        AtLeast { points } => format!(
            "{} >= {} : {}",
            entry.score,
            points,
            entry.branch.unwrap_or(false)
        ),
        Objective { text } | Fail { text } => text.clone(),
        Win => "Mission complete".to_owned(),
    }
}

pub(super) fn show(ctx: &egui::Context, run: &Run) {
    let Some(graph) = &run.course.logic else {
        return;
    };
    let Some(log) = run.logic.trace() else {
        return;
    };
    let max_width = (ctx.screen_rect().width() * 0.45).clamp(156., 480.);
    egui::SidePanel::right("play-logic-monitor")
        .resizable(true)
        .default_width(max_width.min(302.))
        .width_range(156. ..=max_width)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Game Logic");
                ui.monospace(format!("{:.2} s", run.logic.elapsed()));
            });
            ui.separator();
            let available = ui.available_height();
            ui.horizontal_wrapped(|ui| {
                ui.strong("Live values");
                ui.label(format!("Score  {}", run.logic.score));
            });
            egui::ScrollArea::vertical()
                .id_salt("watches")
                .max_height((available * 0.28).max(54.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut flags = BTreeSet::new();
                    for (i, n) in graph.nodes.iter().enumerate() {
                        match &n.kind {
                            Kind::Set { flag, .. } | Kind::Branch { flag }
                                if flags.insert(flag.as_str()) =>
                            {
                                let value = run.logic.flag(flag);
                                ui.horizontal_wrapped(|ui| {
                                    ui.colored_label(
                                        if value { C::LIGHT_GREEN } else { C::LIGHT_RED },
                                        if value { "True" } else { "False" },
                                    );
                                    ui.label(flag);
                                });
                            }
                            Kind::Timer { seconds } => {
                                let remaining = seconds - run.logic.elapsed();
                                if remaining > 0. {
                                    ui.label(format!("#{}  Timer   {remaining:.2} s left", i + 1));
                                } else {
                                    ui.label(format!("#{}  Timer   elapsed", i + 1));
                                }
                            }
                            _ => {}
                        }
                    }
                });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong("Execution");
                ui.small("Newest first");
            });
            egui::ScrollArea::vertical()
                .id_salt("logic-trace")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if log.is_empty() {
                        ui.weak("Waiting for the first event.");
                    }
                    for entry in log.iter().rev() {
                        let Some(n) = graph.nodes.get(entry.id) else {
                            continue;
                        };
                        let color = if n.kind.event() {
                            C::from_rgb(251, 147, 105)
                        } else if let Some(result) = entry.branch {
                            if result {
                                C::LIGHT_GREEN
                            } else {
                                C::LIGHT_RED
                            }
                        } else {
                            C::LIGHT_BLUE
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!("{:.2}", entry.at));
                            ui.colored_label(
                                color,
                                format!("#{}  {}", entry.id + 1, n.kind.title()),
                            );
                        });
                        ui.label(detail(&n.kind, entry));
                        ui.separator();
                    }
                });
        });
}
