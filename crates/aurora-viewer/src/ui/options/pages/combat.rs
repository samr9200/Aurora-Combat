use super::Cx;
use crate::ui::options::cx::{Nothing, field};
use crate::ui::options::swatch;
use aurora_i18n::tr;

pub const AIMING: usize = 0;
pub const FEEDBACK: usize = 1;
pub const FACTIONS: usize = 2;
pub const PERFORMANCE: usize = 3;

pub fn page(cx: &mut Cx, tab: usize) {
    match tab {
        AIMING => aiming(cx),
        FEEDBACK => feedback(cx),
        FACTIONS => factions(cx),
        PERFORMANCE => performance(cx),
        _ => {}
    }
}

fn performance(cx: &mut Cx) {
    use crate::battle_profile::{Status, folder};
    use crate::ui::widgets::flat_button;

    cx.group(tr!("combat-projectiles"), |cx| {
        cx.toggle(
            tr!("combat-bullet-travel"),
            tr!("combat-bullet-travel-tip"),
            &field!(combat.bullet_travel),
        );
        cx.note(tr!("combat-bullet-travel-tip"));
    });
    cx.group(tr!("combat-battle-profile"), |cx| {
        cx.note(tr!("combat-battle-note"));
        let recording = matches!(cx.st.battle.status, Status::Recording(_));
        cx.conditional(!recording, |cx| {
            cx.toggle(
                tr!("combat-battle-hardware"),
                tr!("combat-battle-hardware-tip"),
                &field!(combat.battle_hardware),
            );
        });
        let p = cx.p;
        cx.wide().row_with(tr!("combat-battle-session"), "", &Nothing, |ui, _, st, _| {
            let b = &mut st.battle;
            let action = if recording {
                tr!("combat-battle-stop")
            } else {
                tr!("combat-battle-start")
            };
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(!matches!(b.status, Status::Saving), |ui| {
                    if flat_button(ui, &p, action).clicked() {
                        b.toggle = true;
                    }
                });
                if flat_button(ui, &p, tr!("combat-battle-folder")).clicked() {
                    let path = folder();
                    b.folder_failed = std::fs::create_dir_all(&path)
                        .and_then(|_| crate::logging::open_directory(&path))
                        .is_err();
                }
            });
            false
        });
        match &cx.st.battle.status {
            Status::Ready => {}
            Status::Recording(start) => {
                let elapsed = start.elapsed().as_secs();
                let time = format!("{:02}:{:02}:{:02}", elapsed / 3600, elapsed / 60 % 60, elapsed % 60);
                cx.note(&tr!("combat-battle-recording", time = time));
            }
            Status::Saving => cx.note(tr!("combat-battle-saving")),
            Status::Saved(name) => cx.note(&tr!("combat-battle-saved", file = name.as_str())),
            Status::Failed => cx.note(tr!("combat-battle-failed")),
        }
        if cx.st.battle.folder_failed {
            cx.note(tr!("combat-battle-folder-failed"));
        }
    });
}

fn preview(cx: &mut Cx) {
    let p = cx.p;
    let label = tr!("combat-preview-camera");
    cx.wide().section_body().row_with(label, "", &Nothing, |ui, s, st, _| {
        st.combat_preview.show(ui, &p, s);
        false
    });
}

fn aiming(cx: &mut Cx) {
    cx.group(tr!("combat-shoulder"), |cx| {
        cx.toggle(tr!("combat-shoulder"), tr!("combat-shoulder-tip"), &field!(camera.combat_shoulder));
        cx.conditional(cx.s.camera.combat_shoulder, |cx| {
            preview(cx);
            cx.slider(tr!("combat-shoulder-side"), "", &field!(camera.shoulder_side), -1.5..=1.5, " m");
            cx.slider(tr!("combat-shoulder-distance"), "", &field!(camera.shoulder_back), 0.5..=4.0, " m");
            cx.slider(tr!("combat-shoulder-height"), "", &field!(camera.shoulder_height), -0.5..=1.0, " m");
            reset(cx, tr!("combat-shoulder"), |s| {
                let d = crate::camera::CameraSettings::default();
                s.camera.shoulder_side = d.shoulder_side;
                s.camera.shoulder_back = d.shoulder_back;
                s.camera.shoulder_height = d.shoulder_height;
            });
        });
    });
    cx.group(tr!("combat-aids"), |cx| {
        cx.toggle(
            tr!("ui-options-camera-combat"),
            tr!("ui-options-camera-combat-tip"),
            &field!(camera.mouselook_combat),
        );
        cx.subs_spaced(!cx.s.camera.mouselook_combat, |cx| {
            cx.toggle(
                tr!("ui-options-crosshair-target-color"),
                tr!("ui-options-crosshair-target-color-tip"),
                &field!(crosshair.target_color),
            );
            cx.toggle(
                tr!("ui-options-camera-combat-markers"),
                tr!("ui-options-camera-combat-markers-tip"),
                &field!(camera.mouselook_iff),
            );
            cx.subs(!cx.s.camera.mouselook_iff, |cx| {
                cx.slider(
                    tr!("ui-options-camera-combat-range"),
                    "",
                    &field!(camera.mouselook_iff_range),
                    0.0..=500.0,
                    " m",
                );
            });
        });
        cx.toggle(tr!("combat-ads"), tr!("combat-ads-tip"), &field!(camera.combat_ads));
        cx.subs(!cx.s.camera.combat_ads, |cx| {
            cx.slider_whole(tr!("combat-ads-fov"), "", &field!(camera.ads_fov_degrees), 10.0..=100.0, "°");
            cx.slider(tr!("combat-ads-sensitivity"), "", &field!(camera.ads_sensitivity), 0.05..=2.0, "×");
            cx.slider_whole(
                tr!("combat-ads-transition"),
                "",
                &field!(camera.ads_transition_ms),
                0.0..=800.0,
                " ms",
            );
            reset(cx, tr!("combat-ads"), |s| {
                let d = crate::camera::CameraSettings::default();
                s.camera.ads_fov_degrees = d.ads_fov_degrees;
                s.camera.ads_sensitivity = d.ads_sensitivity;
                s.camera.ads_transition_ms = d.ads_transition_ms;
            });
        });
    });
}

fn feedback(cx: &mut Cx) {
    cx.group(tr!("combat-feedback"), |cx| {
        cx.toggle(tr!("combat-hitmarkers"), tr!("combat-bridge-tip"), &field!(combat.hitmarkers));
        cx.subs(!cx.s.combat.hitmarkers, |cx| {
            cx.slider(tr!("combat-hit-duration"), "", &field!(combat.hit_duration), 0.1..=1.0, " s");
            reset(cx, tr!("combat-hitmarkers"), |s| {
                s.combat.hit_duration = crate::world::combat::Settings::default().hit_duration;
            });
        });
        cx.toggle(
            tr!("combat-damage-reports"),
            tr!("combat-bridge-tip"),
            &field!(combat.damage_reports),
        );
        cx.subs(!cx.s.combat.damage_reports, |cx| {
            cx.slider(tr!("combat-damage-duration"), "", &field!(combat.damage_duration), 0.5..=5.0, " s");
            cx.toggle(tr!("combat-damage-icons"), "", &field!(combat.damage_icons));
            reset(cx, tr!("combat-damage-reports"), |s| {
                let d = crate::world::combat::Settings::default();
                s.combat.damage_duration = d.damage_duration;
                s.combat.damage_icons = d.damage_icons;
            });
        });
        cx.slider(tr!("combat-hud-scale"), "", &field!(combat.hud_scale), 0.65..=2.0, "×");
        cx.slider(tr!("combat-hud-opacity"), "", &field!(combat.hud_opacity), 0.15..=1.0, "");
        cx.toggle(tr!("combat-rez-queue"), tr!("combat-rez-queue-tip"), &field!(combat.rez_queue));
    });
    cx.group(tr!("combat-feed-appearance"), |cx| {
        cx.toggle(tr!("combat-kill-feed"), tr!("combat-bridge-tip"), &field!(combat.kill_feed));
        cx.subs(!cx.s.combat.kill_feed, |cx| {
            cx.note(tr!("combat-feed-preview-tip"));
            let p = cx.p;
            cx.row_with(tr!("combat-feed-position"), "", &field!(combat.feed_position), |ui, s, _, _| {
                let reset = crate::ui::widgets::flat_button(ui, &p, tr!("common-reset")).clicked();
                if reset {
                    s.combat.feed_position = crate::world::combat::Settings::default().feed_position;
                    crate::ui::layout::reset_window(ui.ctx(), egui::Id::unique(crate::ui::combat_feedback::FEED_ID));
                }
                reset
            });
            cx.slider(tr!("combat-feed-scale"), "", &field!(combat.feed_scale), 0.65..=2.0, "×");
            cx.slider(tr!("combat-feed-opacity"), "", &field!(combat.feed_opacity), 0.0..=1.0, "");
            cx.slider_whole(tr!("combat-feed-duration"), "", &field!(combat.feed_duration), 2.0..=30.0, " s");
            cx.slider(tr!("combat-feed-entries"), "", &field!(combat.feed_entries), 1..=15, "");
            cx.toggle(tr!("combat-feed-right"), "", &field!(combat.feed_right));
            cx.toggle(tr!("combat-feed-icons"), "", &field!(combat.feed_icons));
            cx.toggle(tr!("combat-feed-damage"), "", &field!(combat.feed_damage));
            cx.toggle(tr!("combat-feed-names"), "", &field!(combat.feed_names));
            reset(cx, tr!("combat-feed-appearance"), |s| {
                let d = crate::world::combat::Settings::default();
                s.combat.feed_right = d.feed_right;
                s.combat.feed_scale = d.feed_scale;
                s.combat.feed_opacity = d.feed_opacity;
                s.combat.feed_duration = d.feed_duration;
                s.combat.feed_entries = d.feed_entries;
                s.combat.feed_icons = d.feed_icons;
                s.combat.feed_damage = d.feed_damage;
                s.combat.feed_names = d.feed_names;
            });
        });
    });
}

fn factions(cx: &mut Cx) {
    let p = cx.p;
    cx.wide()
        .section_body()
        .row_with(tr!("combat-faction-preview"), "", &Nothing, |ui, s, st, _| {
            st.combat_faction_feed = crate::ui::options::combat_preview::faction_preview(
                ui,
                &p,
                s,
                &mut st.faction_preview_selection,
                &mut st.faction_preview_relation,
                &mut st.combat_preview,
            );
            false
        });
    cx.group(tr!("combat-tab-factions"), |cx| {
        cx.toggle(tr!("group-colors-enabled"), tr!("group-colors-help"), &field!(group_colors.enabled));
        cx.subs(!cx.s.group_colors.enabled, |cx| {
            cx.combo(
                tr!("group-colors-priority"),
                tr!("group-colors-priority-tip"),
                &field!(group_colors.relation_priority),
                &[
                    (false, tr!("group-colors-faction-priority")),
                    (true, tr!("group-colors-relation-priority")),
                ],
            );
            let p = cx.p;
            cx.note(tr!("combat-faction-order-tip"));
            cx.wide()
                .row_with(tr!("group-colors-rules"), "", &field!(group_colors.rules), |ui, settings, st, _| {
                    let rules = &mut settings.group_colors.rules;
                    let mut changed = false;
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let input = ui.add(
                                egui::TextEdit::singleline(&mut st.group_color_name)
                                    .hint_text(tr!("group-colors-name"))
                                    .desired_width(180.0),
                            );
                            let add = crate::ui::widgets::action_button_if(
                                ui,
                                &p,
                                "plus",
                                tr!("group-colors-add"),
                                crate::ui::widgets::ActionKind::Primary,
                                egui::vec2(0.0, 26.0),
                                !st.group_color_name.trim().is_empty(),
                            )
                            .clicked()
                                || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            let name = st.group_color_name.trim();
                            if add && !name.is_empty() && !rules.iter().any(|rule| rule.name.eq_ignore_ascii_case(name)) {
                                rules.push(crate::world::group_colors::Rule {
                                    id: uuid::Uuid::new_v4(),
                                    name: name.to_owned(),
                                    color: p.violet_light.to_array(),
                                    groups: Vec::new(),
                                });
                                st.group_color_name.clear();
                                changed = true;
                            }
                        });
                        let mut remove = None;
                        let mut moved = None;
                        let count = rules.len();
                        for (index, rule) in rules.iter_mut().enumerate() {
                            ui.push_id(rule.id, |ui| {
                                let state = egui::collapsing_header::CollapsingState::load_with_default_open(
                                    ui.ctx(),
                                    ui.make_persistent_id("faction"),
                                    false,
                                );
                                state
                                    .show_header(ui, |ui| {
                                        changed |= swatch(ui, &p, rule.id, &mut rule.color);
                                        if ui
                                            .selectable_label(
                                                st.faction_preview_selection == Some(rule.id),
                                                format!("{} ({})", rule.name, rule.groups.len()),
                                            )
                                            .clicked()
                                        {
                                            st.faction_preview_selection = Some(rule.id);
                                        }
                                        if crate::ui::widgets::icon_button(ui, &p, "arrow-up", tr!("combat-faction-earlier"), index > 0) {
                                            moved = Some((index, index - 1));
                                        }
                                        if crate::ui::widgets::icon_button(
                                            ui,
                                            &p,
                                            "arrow-down",
                                            tr!("combat-faction-later"),
                                            index + 1 < count,
                                        ) {
                                            moved = Some((index, index + 1));
                                        }
                                    })
                                    .body(|ui| {
                                        ui.horizontal(|ui| {
                                            changed |= ui.add(egui::TextEdit::singleline(&mut rule.name).desired_width(132.0)).changed();
                                            if crate::ui::widgets::flat_button(ui, &p, tr!("group-colors-remove")).clicked() {
                                                remove = Some(rule.id);
                                            }
                                        });
                                        let mut remove_group = None;
                                        for group in &rule.groups {
                                            ui.horizontal(|ui| {
                                                ui.label(&group.name);
                                                if crate::ui::widgets::icon_button(ui, &p, "x", tr!("group-colors-remove"), true) {
                                                    remove_group = Some(group.id);
                                                }
                                            });
                                        }
                                        if let Some(id) = remove_group {
                                            rule.groups.retain(|group| group.id != id);
                                            changed = true;
                                        }
                                        if crate::ui::widgets::action_button(
                                            ui,
                                            &p,
                                            "plus",
                                            tr!("group-colors-assign"),
                                            crate::ui::widgets::ActionKind::Flat,
                                            egui::vec2(0.0, 26.0),
                                        )
                                        .clicked()
                                        {
                                            st.group_color_picker = Some(rule.id);
                                            st.group_color_selection = None;
                                            st.group_color_picker_raise = true;
                                        }
                                    });
                            });
                        }
                        if let Some((from, to)) = moved {
                            rules.swap(from, to);
                            changed = true;
                        }
                        if let Some(id) = remove {
                            rules.retain(|rule| rule.id != id);
                            changed = true;
                        }
                    });
                    changed
                });
        });
        cx.link_setting(tr!("ui-options-name-tag-color"), "", tr!("common-open"), "colors.relation_names");
    });
}

fn reset(cx: &mut Cx, label: &str, reset: impl FnOnce(&mut crate::settings::Settings)) {
    let p = cx.p;
    cx.row(label, "", &Nothing, |ui, s| {
        if crate::ui::widgets::flat_button(ui, &p, tr!("common-reset")).clicked() {
            reset(s);
            true
        } else {
            false
        }
    });
}
