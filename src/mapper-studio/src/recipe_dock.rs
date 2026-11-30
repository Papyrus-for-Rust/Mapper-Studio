use super::Tab;
use eframe::egui::{self, Color32, Id, PointerButton, Rect, Stroke, StrokeKind};
use egui_dock::{DockState, Node, NodeIndex};

pub(super) const SIDEBAR_FRACTION: f32 = 0.22;
const LEFT_DROP_WIDTH: f32 = 32.0;

fn drag_id() -> Id {
    Id::new("mapper-recipe-sidebar-drag")
}

pub(super) fn track_drag(tab: Tab, response: &egui::Response) {
    if matches!(tab, Tab::Recipe(_) | Tab::RecipeAdd)
        && response.is_pointer_button_down_on()
        && response
            .ctx
            .input(|input| input.pointer.button_pressed(PointerButton::Primary))
    {
        response
            .ctx
            .data_mut(|data| data.insert_temp(drag_id(), (tab, response.id)));
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    dock: &mut DockState<Tab>,
    draw: impl FnOnce(&mut egui::Ui, &mut DockState<Tab>),
) {
    let ctx = ui.ctx().clone();
    let bounds = ui.available_rect_before_wrap();
    let (down, released, pointer) = ui.input(|input| {
        (
            input.pointer.primary_down(),
            input.pointer.button_released(PointerButton::Primary),
            input.pointer.interact_pos(),
        )
    });
    let candidate = ctx.data_mut(|data| {
        let candidate = data.get_temp::<(Tab, Id)>(drag_id());
        if !down {
            data.remove::<(Tab, Id)>(drag_id());
        }
        candidate
    });
    let target = candidate.filter(|_| {
        pointer.is_some_and(|pos| bounds.contains(pos) && pos.x <= bounds.left() + LEFT_DROP_WIDTH)
    });
    let sidebar = target.and_then(|_| sidebar(dock));
    // Save the anchor before egui_dock handles its own drop on the hovered leaf.
    let drop = target
        .filter(|(_, id)| released && ctx.drag_stopped_id() == Some(*id))
        .map(|(tab, _)| {
            let anchor =
                sidebar.and_then(|leaf| leaf.tabs.iter().copied().find(|item| *item != tab));
            (tab, anchor)
        });
    let preview = target
        .filter(|(_, id)| down && ctx.dragged_id() == Some(*id))
        .map(|_| {
            sidebar.map_or_else(
                || {
                    Rect::from_min_max(
                        bounds.min,
                        egui::pos2(
                            bounds.left() + bounds.width() * SIDEBAR_FRACTION,
                            bounds.bottom(),
                        ),
                    )
                },
                |leaf| leaf.rect,
            )
        });

    draw(ui, dock);

    if let Some((tab, anchor)) = drop {
        restore_sidebar(dock, tab, anchor);
        ctx.request_repaint();
    } else if let Some(preview) = preview {
        let color = ui.visuals().selection.stroke.color;
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, drag_id()))
            .rect(
                preview,
                4.0,
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36),
                Stroke::new(2.0, color),
                StrokeKind::Inside,
            );
    }
}

fn sidebar(dock: &DockState<Tab>) -> Option<&egui_dock::LeafNode<Tab>> {
    let tree = dock.main_surface();
    tree.root_node()?;
    let mut left = NodeIndex::root();
    while matches!(tree[left], Node::Horizontal(_)) {
        left = left.left();
    }
    tree[left].get_leaf().filter(|leaf| {
        leaf.tabs
            .iter()
            .all(|tab| matches!(tab, Tab::Recipe(_) | Tab::RecipeAdd))
    })
}

fn restore_sidebar(dock: &mut DockState<Tab>, tab: Tab, anchor: Option<Tab>) {
    let Some(source) = dock.find_tab(&tab) else {
        return;
    };
    if let Some(anchor) = anchor.and_then(|anchor| dock.find_tab(&anchor)) {
        let sidebar = anchor.node_path();
        if source.node_path() != sidebar
            && let Ok(leaf) = dock.leaf(sidebar)
        {
            let index = leaf
                .tabs
                .iter()
                .position(|tab| *tab == Tab::RecipeAdd)
                .filter(|_| tab != Tab::RecipeAdd)
                .unwrap_or(leaf.tabs.len());
            dock.move_tab(
                source,
                (
                    sidebar,
                    egui_dock::TabInsert::Insert(egui_dock::TabIndex(index)),
                ),
            );
        }
    } else {
        let Some(tab) = dock.remove_tab(source) else {
            return;
        };
        if dock.main_surface().is_empty() {
            dock.main_surface_mut().push_to_first_leaf(tab);
        } else {
            dock.main_surface_mut()
                .split_left(NodeIndex::root(), SIDEBAR_FRACTION, vec![tab]);
        }
    }
    if let Some(path) = dock.find_tab(&tab) {
        let _ = dock.set_active_tab(path);
        dock.set_focused_node_and_surface(path.node_path());
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FIRST_RECIPE, layout, workbench_style};
    use super::*;
    use egui::{Event, Pos2, RawInput, pos2, vec2};
    use egui_dock::{DockArea, TabViewer};

    const RECIPE: Tab = Tab::Recipe(FIRST_RECIPE);

    #[derive(Default)]
    struct Viewer {
        recipe_title: Option<Pos2>,
    }

    impl TabViewer for Viewer {
        type Tab = Tab;

        fn id(&mut self, tab: &mut Tab) -> Id {
            Id::new(format!("{tab:?}"))
        }

        fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
            format!("{tab:?}").into()
        }

        fn ui(&mut self, _: &mut egui::Ui, _: &mut Tab) {}

        fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
            track_drag(*tab, response);
            if *tab == RECIPE {
                self.recipe_title = Some(response.rect.center());
            }
        }
    }

    #[test]
    fn recipe_docks_beside_queue_after_returning_from_preview() {
        for keep_add_tab in [false, true] {
            let ctx = egui::Context::default();
            let mut dock = layout();
            if !keep_add_tab {
                dock.remove_tab(dock.find_tab(&Tab::RecipeAdd).unwrap());
            }
            let mut viewer = Viewer::default();
            let mut bounds = Rect::NOTHING;
            let mut frame = |state: &mut DockState<Tab>, viewer: &mut Viewer, events| {
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 680.))),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            bounds = ui.available_rect_before_wrap();
                            show(ui, state, |ui, state| {
                                DockArea::new(state)
                                    .style(workbench_style::dock(ui))
                                    .show_inside(ui, viewer);
                            });
                        });
                    },
                );
                output.textures_delta.clear();
                bounds
            };
            frame(&mut dock, &mut viewer, vec![]);
            let home = dock.find_tab(&Tab::Home).unwrap().node_path();
            let preview = dock.leaf(home).unwrap().rect.center();
            let mut drag = |state: &mut DockState<Tab>, viewer: &mut Viewer, destination| {
                let source = viewer.recipe_title.unwrap();
                let button = |pos, pressed| Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Default::default(),
                };
                for events in [
                    vec![Event::PointerMoved(source), button(source, true)],
                    vec![Event::PointerMoved(source + vec2(0., 18.))],
                    vec![Event::PointerMoved(destination)],
                    vec![],
                    vec![button(destination, false)],
                ] {
                    frame(state, viewer, events);
                }
                frame(state, viewer, vec![])
            };
            let bounds = drag(&mut dock, &mut viewer, preview);
            let recipe = dock.find_tab(&RECIPE).unwrap().node_path();
            let queue = dock.find_tab(&Tab::Queue).unwrap().node_path();
            let home = dock.find_tab(&Tab::Home).unwrap().node_path();
            assert_eq!(recipe, home, "Recipe should dock as a tab in the preview");

            let queue_rect = dock.leaf(queue).unwrap().rect;
            drag(
                &mut dock,
                &mut viewer,
                pos2(bounds.left() + 12., queue_rect.center().y),
            );
            let recipe = dock
                .leaf(dock.find_tab(&RECIPE).unwrap().node_path())
                .unwrap();
            let queue = dock
                .leaf(dock.find_tab(&Tab::Queue).unwrap().node_path())
                .unwrap();
            let home = dock
                .leaf(dock.find_tab(&Tab::Home).unwrap().node_path())
                .unwrap();
            assert!(recipe.rect.right() <= queue.rect.left());
            assert_eq!(recipe.rect.top(), home.rect.top());
            assert_eq!(recipe.rect.bottom(), queue.rect.bottom());
            assert_eq!(home.rect.left(), queue.rect.left());
            if keep_add_tab {
                assert_eq!(recipe.tabs, [RECIPE, Tab::RecipeAdd]);
            }
        }
    }
}
