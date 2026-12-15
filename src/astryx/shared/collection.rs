//! Long lists and grids that draw only what is on screen, with the selection desktop apps
//! expect: a click picks one, Ctrl (⌘ on macOS) toggles, Shift extends from the last pick.
use std::{borrow::Cow, collections::BTreeSet, rc::Rc};

use rune::{Color, Cursor, El, GrowthSpec, Mods, Tx, col, row};
use rune_kit::ScrollBar;

use super::{
    Checkbox, Kit,
    layout::LAYOUT,
    theme::{FOCUS_RING_OFFSET, FOCUS_RING_WIDTH},
};

/// Which items of a list are selected, by id, and the one a Shift-click extends from.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    ids: BTreeSet<String>,
    anchor: Option<String>,
}

/// How a "select all" box over a list shows a [`Selection`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectAll {
    None,
    Some,
    All,
}

impl Selection {
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.ids.iter().map(String::as_str)
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Only `id`, which becomes the anchor.
    pub fn select_only(&mut self, id: &str) {
        self.ids.clear();
        self.ids.insert(id.to_owned());
        self.anchor = Some(id.to_owned());
    }

    /// Adds or removes `id`, which becomes the anchor.
    pub fn toggle(&mut self, id: &str) {
        if !self.ids.remove(id) {
            self.ids.insert(id.to_owned());
        }
        self.anchor = Some(id.to_owned());
    }

    pub fn select_all(&mut self, ids: impl IntoIterator<Item = String>) {
        self.ids.extend(ids);
    }

    /// The state a "select all" box shows over `total` items.
    pub fn select_all_state(&self, total: usize) -> SelectAll {
        match self.ids.len() {
            0 => SelectAll::None,
            n if n >= total && total > 0 => SelectAll::All,
            _ => SelectAll::Some,
        }
    }

    /// A press on `id` with `mods` held, in a list whose ids in order are `ids`.
    pub fn press(&mut self, id: &str, mods: Mods, ids: &[String]) {
        let anchor = self.anchor.clone();
        match anchor.and_then(|anchor| ids.iter().position(|other| *other == anchor)) {
            Some(from) if mods.shift => {
                let to = ids.iter().position(|other| other == id).unwrap_or(from);
                let (a, b) = (from.min(to), from.max(to));
                if !mods.cmd {
                    self.ids.clear();
                }
                self.ids.extend(ids[a..=b].iter().cloned());
            }
            _ if mods.cmd => self.toggle(id),
            _ => self.select_only(id),
        }
    }
}

/// The "select all" box over a list: checked when every item is, mixed when some are.
pub fn select_all_box<S: 'static>(k: &Kit, state: SelectAll, label: &str, toggle: impl Fn(&mut S) + 'static) -> El {
    Checkbox::new(state == SelectAll::All)
        .indeterminate(state == SelectAll::Some)
        .label(label)
        .on_toggle(toggle)
        .build(k)
}

type IdFn<S> = Rc<dyn for<'a> Fn(&'a S, usize) -> Cow<'a, str>>;
type SelectionFn<S> = Rc<dyn Fn(&S) -> &Selection>;
type SelectionMutFn<S> = Rc<dyn Fn(&mut S) -> &mut Selection>;

/// What a press on item `id` does to the selection.
fn press_item<S: 'static>(
    id: String,
    count: Rc<dyn Fn(&S) -> usize>,
    ids: IdFn<S>,
    selection_mut: SelectionMutFn<S>,
) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |s: &mut S, tx: &mut Tx| {
        let order: Vec<String> = (0..count(s)).map(|i| ids(s, i).into_owned()).collect();
        selection_mut(s).press(&id, tx.mods(), &order);
    }
}

/// One selectable item's frame: the accent layer while selected, the hover layer otherwise.
fn frame(k: &Kit, base: El, selected: bool) -> El {
    let base = base
        .role("option")
        .checked(selected)
        .focusable(true)
        .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
        .cursor(Cursor::Pointer)
        .radius(k.radius.sm);
    if selected { base.fill(k.c.layer_04) } else { base.fill(Color::TRANSPARENT).hover(k.c.hover).press(k.c.pressed) }
}

/// A long list that builds only the rows on screen, inside its own scroll. `id` names item `i`
/// (unique, stable while it exists); `row` draws item `i`'s content, told whether it is
/// selected. Rows are `row_height` tall, a small gap apart; each is keyed by its id.
#[allow(clippy::too_many_arguments)]
pub fn virtual_list<S: 'static>(
    k: &'static Kit,
    key: &str,
    label: &str,
    count: usize,
    row_height: f32,
    id: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static,
    selection: impl Fn(&S) -> &Selection + 'static,
    selection_mut: impl Fn(&mut S) -> &mut Selection + 'static,
    row_content: impl Fn(&S, usize, bool) -> El + 'static,
) -> El {
    let ids: IdFn<S> = Rc::new(id);
    let selection: SelectionFn<S> = Rc::new(selection);
    let selection_mut: SelectionMutFn<S> = Rc::new(selection_mut);
    let counter: Rc<dyn Fn(&S) -> usize> = Rc::new(move |_: &S| count);
    let (key_ids, build_ids) = (ids.clone(), ids);
    // Rows sit a hair apart so neighbouring selected rows read as separate items.
    let gap = LAYOUT.spacing.small;
    col()
        .key(format!("{key}-scroll"))
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(
            col()
                .key(key.to_owned())
                .role("listbox")
                .label(label.to_owned())
                .multiselectable(true)
                .w_full()
                .growth(GrowthSpec::default())
                .virtual_rows(
                    count,
                    row_height + gap,
                    move |s: &S, i| key_ids(s, i),
                    move |s: &S, i| {
                        let id = build_ids(s, i).into_owned();
                        let selected = selection(s).contains(&id);
                        let press = press_item(id, counter.clone(), build_ids.clone(), selection_mut.clone());
                        col().w_full().h(row_height + gap).pb(gap).child(
                            frame(k, row().w_full().h(row_height).px(LAYOUT.spacing.inline).center_y(), selected)
                                .on_press(press)
                                .child(row_content(s, i, selected)),
                        )
                    },
                ),
        )
        .scroll_bar_styled(super::scroll_bar_style(k))
}

/// A grid of equal cells, `columns` to a row, that builds only the rows on screen, inside its
/// own scroll. `cell` draws item `i`, told whether it is selected; selection works as in
/// [`virtual_list`].
#[allow(clippy::too_many_arguments)]
pub fn virtual_grid<S: 'static>(
    k: &'static Kit,
    key: &str,
    label: &str,
    count: usize,
    columns: usize,
    row_height: f32,
    id: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static,
    selection: impl Fn(&S) -> &Selection + 'static,
    selection_mut: impl Fn(&mut S) -> &mut Selection + 'static,
    cell: impl Fn(&S, usize, bool) -> El + 'static,
) -> El {
    let columns = columns.max(1);
    let ids: IdFn<S> = Rc::new(id);
    let selection: SelectionFn<S> = Rc::new(selection);
    let selection_mut: SelectionMutFn<S> = Rc::new(selection_mut);
    let counter: Rc<dyn Fn(&S) -> usize> = Rc::new(move |_: &S| count);
    let gap = LAYOUT.spacing.group;
    let key_ids = ids.clone();
    col()
        .key(format!("{key}-scroll"))
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(
            col()
                .key(key.to_owned())
                .role("listbox")
                .label(label.to_owned())
                .multiselectable(true)
                .w_full()
                .growth(GrowthSpec::default())
                .virtual_rows(
                    count.div_ceil(columns),
                    row_height + gap,
                    move |s: &S, r| key_ids(s, r * columns),
                    move |s: &S, r| {
                        let mut line = row().w_full().h(row_height + gap).pb(gap).gap(gap);
                        for i in r * columns..(r * columns + columns).min(count) {
                            let id = ids(s, i).into_owned();
                            let selected = selection(s).contains(&id);
                            let press = press_item(id.clone(), counter.clone(), ids.clone(), selection_mut.clone());
                            line = line.child(
                                frame(k, col().key(id).w(0.0).grow(1.0).min_w(0.0).h_full(), selected)
                                    .padding(LAYOUT.spacing.small)
                                    .on_press(press)
                                    .child(cell(s, i, selected)),
                            );
                        }
                        // Keep a short last row's cells as wide as the others.
                        for _ in (count.min(r * columns + columns) - r * columns)..columns {
                            line = line.child(col().w(0.0).grow(1.0));
                        }
                        line
                    },
                ),
        )
        .scroll_bar_styled(super::scroll_bar_style(k))
}
