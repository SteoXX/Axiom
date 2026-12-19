//! Layout only. The engine is the sole authority on plan validity.
use crate::messages::Language;
use axiom_engine::planning::{Task, TaskId};
use dioxus::prelude::*;
use std::{collections::BTreeMap, rc::Rc};

const WIDTH: usize = 224;
const HEIGHT: usize = 100;
const STEP_X: usize = WIDTH + 24;
const STEP_Y: usize = HEIGHT + 32;

// Wait until all parents are placed. A draft can be incomplete or cyclic,
// in which case every task stays reachable through the list.
fn layers(edges: &[Vec<usize>]) -> Option<Vec<Vec<usize>>> {
    let mut placed = vec![false; edges.len()];
    let mut rows = vec![];
    while placed.contains(&false) {
        let row: Vec<_> = edges
            .iter()
            .enumerate()
            .filter(|(i, parents)| {
                !placed[*i] && parents.iter().all(|p| placed.get(*p) == Some(&true))
            })
            .map(|(i, _)| i)
            .collect();
        if row.is_empty() {
            return None;
        }
        for &i in &row {
            placed[i] = true;
        }
        rows.push(row);
    }
    Some(rows)
}

#[derive(Default)]
struct Layout {
    width: usize,
    height: usize,
    positions: Vec<(usize, usize)>,
    order: Vec<usize>,
    lines: Vec<(usize, usize, String)>,
}

fn layout(tasks: &[Task]) -> Option<Layout> {
    let index: BTreeMap<_, _> = tasks.iter().enumerate().map(|(i, t)| (&t.id, i)).collect();
    if tasks.len() != index.len() {
        return None;
    }
    let edges: Vec<Vec<_>> = tasks
        .iter()
        .map(|t| {
            t.dependencies
                .iter()
                .map(|p| index.get(p).copied())
                .collect()
        })
        .collect::<Option<_>>()?;
    let rows = layers(&edges)?;
    let width = rows.iter().map(Vec::len).max()? * STEP_X;
    let mut canvas = Layout {
        width,
        height: rows.len() * STEP_Y,
        positions: vec![(0, 0); tasks.len()],
        ..Layout::default()
    };
    for (row, nodes) in rows.iter().enumerate() {
        let start = (width - nodes.len() * STEP_X) / 2 + 12;
        for (col, &i) in nodes.iter().enumerate() {
            canvas.positions[i] = (start + col * STEP_X, row * STEP_Y + 24);
            canvas.order.push(i);
        }
    }
    for (child, parents) in edges.iter().enumerate() {
        let (x2, y2) = canvas.positions[child];
        let x2 = x2 + WIDTH / 2;
        for &parent in parents {
            let (x1, y1) = canvas.positions[parent];
            let (x1, y1) = (x1 + WIDTH / 2, y1 + HEIGHT);
            let mid = (y1 + y2) / 2;
            let path = if y2 - y1 <= STEP_Y {
                format!("M{x1} {y1} C{x1} {mid} {x2} {mid} {x2} {y2}")
            } else {
                // A long dependency passes outside intermediate cards.
                let side = if x1 < width / 2 { 4 } else { width - 4 };
                let a = y1 + 20;
                let b = y2 - 20;
                format!("M{x1} {y1} Q{x1} {a} {side} {a} V{b} Q{x2} {b} {x2} {y2}")
            };
            canvas.lines.push((parent, child, path));
        }
    }
    Some(canvas)
}

fn next_index(key: Key, at: usize, len: usize) -> Option<usize> {
    match key {
        Key::ArrowUp | Key::ArrowLeft => Some(at.saturating_sub(1)),
        Key::ArrowDown | Key::ArrowRight => Some((at + 1).min(len - 1)),
        Key::Home => Some(0),
        Key::End => Some(len - 1),
        _ => None,
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Viewport {
    list: Option<bool>,
    zoom: Option<f64>,
    offset: (f64, f64),
}

fn automatic_scale(width: f64, height: f64, grid: &Layout) -> f64 {
    ((width - 18.).max(1.) / grid.width.max(1) as f64)
        .min((height - 18.).max(1.) / grid.height.max(1) as f64)
        .min(1.0)
}

#[component]
pub(crate) fn PlanGraph(
    language: Language,
    tasks: Vec<Task>,
    schedule: Option<axiom_engine::scheduler::Schedule>,
    #[props(default)] eligibility: crate::pipeline::Eligibility,
    selected: Option<TaskId>,
    #[props(default)] waiting: Vec<TaskId>,
    viewport: Option<Signal<Viewport>>,
    onselect: EventHandler<TaskId>,
) -> Element {
    let labels = language.graph();
    let mut width = use_signal(|| 0.0);
    let mut height = use_signal(|| 0.0);
    let local = use_signal(Viewport::default);
    let mut view = viewport.unwrap_or(local);
    let mut buttons = use_signal(BTreeMap::<TaskId, Rc<MountedData>>::new);
    let grid = layout(&tasks);
    let list = view.read().list.unwrap_or(width() < 480.0) || grid.is_none();
    let valid = grid.is_some();
    let grid = grid.unwrap_or_else(|| Layout {
        order: (0..tasks.len()).collect(),
        positions: vec![(0, 0); tasks.len()],
        ..Layout::default()
    });
    let scale = view
        .read()
        .zoom
        .unwrap_or_else(|| automatic_scale(width(), height(), &grid));
    let percentage = (scale * 100.).round() as u16;
    let live = language.live();
    let measured = width() > 0.;
    use_effect(use_reactive((&list, &measured), move |(list, measured)| {
        // Restore only on entry into graph mode. Background observations
        // and changes of selection must leave the user's viewport alone.
        if !list && measured {
            let (left, top) = view.peek().offset;
            dioxus_document::eval(&format!(
                "document.querySelector('.map-window')?.scrollTo({left}, {top})"
            ));
        }
    }));
    // Explicitly reset every inline measurement. WebKit retains previous
    // CSS properties when a reused node receives an empty style from Dioxus.
    let frame = if list {
        "width:auto;height:auto".to_owned()
    } else {
        format!(
            "width:{}px;height:{}px",
            grid.width as f64 * scale,
            grid.height as f64 * scale
        )
    };
    let style = if list {
        "width:auto;height:auto;transform:none".to_owned()
    } else {
        format!(
            "width:{}px;height:{}px;transform:scale({scale})",
            grid.width, grid.height
        )
    };
    let ids: Rc<Vec<_>> = Rc::new(grid.order.iter().map(|&i| tasks[i].id.clone()).collect());
    rsx! {
        style { {include_str!("plan_graph.css")} }
        div { class:"plan-map",
            div {class:"map-breakpoint", "aria-hidden":"true",onresize:move|event|{
                if let Ok(size)=event.get_content_box_size(){width.set(size.width);height.set(size.height);}
            }}
            div {class:"map-tools",
                if valid {
                    button {aria_pressed:!list,onclick:move |_|view.write().list=Some(false),"{labels.graph}"}
                    button {aria_pressed:list,onclick:move |_|view.write().list=Some(true),"{labels.list}"}
                } else { strong {"{labels.list}"} }
                if !list {
                    button {aria_label:labels.zoom_out,disabled:scale<=0.1,onclick:move |_|view.write().zoom=Some((scale-0.1).max(0.1)),"−"}
                    code {"{percentage}%"}
                    button {onclick:move |_|{view.write().zoom=None;view.write().offset=(0.,0.);dioxus_document::eval("document.querySelector('.map-window')?.scrollTo(0,0)");},"{labels.fit}"}
                    button {aria_label:labels.zoom_in,disabled:scale>=1.6,onclick:move |_|view.write().zoom=Some((scale+0.1).min(1.6)),"+"}
                }
            }
            if !valid {p {role:"status","{labels.invalid}"}}
            div { class:if list {"map-list"} else {"map-window"},
                title: if !list {live.pan} else {""},
                onmounted:move |_|{dioxus_document::eval(include_str!("pan.js"));},
                onscroll:move |event| {
                    if !list {view.write().offset=(event.scroll_left(),event.scroll_top());}
                },
                div {style:frame,class:"map-frame",
                    div {style,class:"map-board",
                        if !list {
                            svg {width:"{grid.width}",height:"{grid.height}","aria-hidden":"true",
                                for (p,c,line) in grid.lines {
                                    path {d:line,fill:"none",stroke:if selected.as_ref()==Some(&tasks[c].id)||selected.as_ref()==Some(&tasks[p].id) {"#88b9ff"} else {"#717887"},stroke_width:"1.6"}
                                }
                            }
                        }
                        for (at,&i) in grid.order.iter().enumerate() {
                            {{
                                let task=&tasks[i];
                                let id=task.id.clone();
                                let mount_id=id.clone();
                                let state=schedule.as_ref().and_then(|s|s.tasks.iter().find(|t|t.id==id)).map(|t|t.state);
                                let is_waiting=waiting.contains(&id);
                                let marker=match state {
                                    _ if is_waiting =>"waiting",
                                    Some(axiom_engine::scheduler::TaskState::Active(a)) if a.unknown || a.invalid_scope =>"waiting",
                                    Some(axiom_engine::scheduler::TaskState::Active(_))=>"active",
                                    Some(axiom_engine::scheduler::TaskState::Succeeded)=>"done",
                                    Some(axiom_engine::scheduler::TaskState::Failed)=>"failed",
                                    _=>"",
                                };
                                let status=if is_waiting { language.inbox().waiting } else if let Some(value)=state {eligibility.label(language,value)} else {language.graph_role(task.role)};
                                let role = language.graph_role(task.role);
                                let description = if state.is_some() || is_waiting {
                                    format!("{status} · {role}")
                                } else {
                                    status.to_string()
                                };
                                let ids=ids.clone();
                                let active=selected.as_ref()==Some(&id);
                                let (x,y)=grid.positions[i];
                                let placement=if list {"top:auto;left:auto;width:auto;height:auto".to_owned()} else {format!("top:{y}px;left:{x}px;width:{WIDTH}px;height:{HEIGHT}px")};
                                let parents=if task.dependencies.is_empty() {labels.first.to_string()} else {
                                    format!("{} {}",labels.after,task.dependencies.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))
                                };
                                rsx! {
                                    button { key:"{id}",class:"map-node","data-node":"{id}","data-state":marker,style:placement,aria_pressed:active,aria_label:"{id} · {task.title} · {description} · {parents}",title:"{task.title} · {description} · {parents}",
                                        onmounted:move |event|{buttons.write().insert(mount_id.clone(),event.data());},
                                        onclick:move |_| onselect.call(id.clone()),
                                        onkeydown:move |event|{
                                            if let Some(next)=next_index(event.key(),at,ids.len()) {
                                                event.prevent_default();
                                                let other=ids[next].clone();
                                                if let Some(node)=buttons.peek().get(&other).cloned(){
                                                    spawn(async move {let _=node.set_focus(true).await;});
                                                }
                                                onselect.call(other);
                                            }
                                        },
                                        small {span {"{status}"} code {"{task.id}"}}
                                        strong {"{task.title}"}
                                        if list { small {"{parents}"} }
                                    }
                                }
                            }}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_includes_every_branch_and_depth() {
        let layout = Layout {
            width: 992,
            height: 1188,
            ..Layout::default()
        };
        for (width, height) in [(600., 900.), (1440., 540.)] {
            let zoom = automatic_scale(width, height, &layout);
            assert!(zoom > 0. && 992. * zoom <= width && 1188. * zoom <= height);
        }
    }

    #[test]
    fn places_fork_and_join_in_order_even_if_join_was_first() {
        assert_eq!(
            layers(&[vec![1, 2], vec![3], vec![3], vec![]]),
            Some(vec![vec![3], vec![1, 2], vec![0]])
        );
        assert_eq!(layers(&[vec![1], vec![0]]), None);
        assert_eq!(layers(&[vec![2]]), None);
    }
    #[test]
    fn arrow_navigation_stops_at_boundaries() {
        assert_eq!(next_index(Key::ArrowDown, 2, 3), Some(2));
        assert_eq!(next_index(Key::ArrowLeft, 0, 3), Some(0));
        assert_eq!(next_index(Key::End, 1, 3), Some(2));
        assert_eq!(next_index(Key::Home, 1, 3), Some(0));
        assert_eq!(next_index(Key::Tab, 1, 3), None);
    }
}
