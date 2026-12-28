//! Only the search, floating in the middle of the screen: a field, and the results below it as soon as something is typed.
use super::start::{hints, list, ROW, ROWS};
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;

const W: f32 = 680.0;
const FIELD: f32 = 64.0;
const PAD: f32 = 12.0;
/// Below the results: a gap, the keys, and the edge.
const FOOT: f32 = 10.0 + 20.0 + 16.0;
/// With as many results as there is room for.
pub const FULL: f32 = FIELD + ROWS as f32 * ROW + FOOT;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let w = W.min(ctx.w - 24.0);
    if st.draft(Field::Search).trim().is_empty() {
        return (w, FIELD);
    }
    // Two rows are enough to say that there is nothing.
    (w, FIELD + st.results.len().clamp(2, ROWS) as f32 * ROW + FOOT)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    let top = a.cut_top(FIELD);
    let says = tr("Search apps, files and the web");
    let s = ui.spot(top, says, 28.0, Act::Field(Field::Search));
    s.role = Role::Field;
    s.glow = None;
    let mut q = top.inset(24.0, 0.0);
    ui.p.icon(g::SEARCH, q.cut_left(22.0), 19.0, c.dim);
    q.cut_left(14.0);
    ui.edit(q, Field::Search, says, 20.0);
    if st.draft(Field::Search).trim().is_empty() {
        return;
    }
    let mut a = a.inset(PAD, 0.0);
    a.cut_bottom(16.0);
    let foot = a.cut_bottom(20.0).inset(6.0, 0.0);
    a.cut_bottom(10.0);
    hints(ui, foot, &[("Enter", tr("Open")), ("Ctrl + Enter", tr("As administrator")), ("Shift + Enter", tr("Menu")), ("Esc", tr("Close"))]);
    list(ui, a);
}
