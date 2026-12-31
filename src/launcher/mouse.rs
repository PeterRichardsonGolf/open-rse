//! What a page tells the right stick's pointer as it draws: where its ring is, and the lists and texts that have more.
//! And what it asks of it: whether the ring comes back onto one of its items. `app/mouse.rs` reads all three.

use eframe::egui::{scroll_area::ScrollAreaOutput, Context, Id, Pos2, Rect};

use crate::pad::pointer::Area;

fn ring_id() -> Id {
    Id::new("pad-pointer-ring")
}

fn areas_id() -> Id {
    Id::new("pad-pointer-areas")
}

fn back_id() -> Id {
    Id::new("pad-pointer-back")
}

fn shown_id() -> Id {
    Id::new("pad-pointer-shown")
}

/// Whether the pointer shows: LT and RT are its buttons then
pub(crate) fn showing(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(shown_id(), on));
}

pub(crate) fn shows(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(shown_id())).unwrap_or(false)
}

/// The ring was drawn round `r`: the pointer starts there
pub(crate) fn ringed(ctx: &Context, r: Rect) {
    ctx.data_mut(|d| d.insert_temp(ring_id(), Some(r)));
}

/// The list or text in `r` has more above (`up`) or below (`down`)
pub(crate) fn scrolls(ctx: &Context, r: Rect, up: bool, down: bool) {
    if up || down {
        let area = Area { rect: [r.min.x, r.min.y, r.width(), r.height()], up, down };
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Area>>(areas_id()).push(area));
    }
}

/// The same for one of egui's own scroll areas, once shown
pub(crate) fn scroll_area<R>(ctx: &Context, out: &ScrollAreaOutput<R>) {
    let (top, most) = (out.state.offset().y, out.content_size.y - out.inner_rect.height());
    scrolls(ctx, out.inner_rect, top > 0.5, top < most - 0.5);
}

/// Whether the ring comes back onto the item in `r`: the pointer was just hidden over it
pub(crate) fn adopts(ctx: &Context, r: Rect) -> bool {
    ctx.data(|d| d.get_temp::<(u64, Pos2)>(back_id())).is_some_and(|(frame, at)| frame == ctx.cumulative_frame_nr() && r.contains(at))
}

/// The pointer was hidden at `at`, this frame
pub(super) fn hidden_at(ctx: &Context, at: Pos2) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(back_id(), (frame, at)));
}

/// The ring and the lists of the last frame, taken
pub(super) fn take(ctx: &Context) -> (Option<Rect>, Vec<Area>) {
    ctx.data_mut(|d| (d.remove_temp::<Option<Rect>>(ring_id()).flatten(), d.remove_temp::<Vec<Area>>(areas_id()).unwrap_or_default()))
}
