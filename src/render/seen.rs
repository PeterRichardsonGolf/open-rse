//! The camera as the character pass finds it, for `drawn.rs`'s facts about what a frame drew.

use crate::opengl::*;
use rogue_reborn::drawn::View;

/// The modelview matrix now set: with a body's translation, turn and scale on it, how it is drawn
pub fn current_modelview() -> [f32; 16] {
    let mut m = [0.0f32; 16];
    unsafe { glGetFloatv(GL_MODELVIEW_MATRIX, m.as_mut_ptr()) };
    m
}

/// The modelview and projection matrices now set: the camera, before anything is placed in the level
pub fn current_view() -> View {
    let mut view = View { modelview: [0.0; 16], projection: [0.0; 16] };
    unsafe {
        glGetFloatv(GL_MODELVIEW_MATRIX, view.modelview.as_mut_ptr());
        glGetFloatv(GL_PROJECTION_MATRIX, view.projection.as_mut_ptr());
    }
    view
}
