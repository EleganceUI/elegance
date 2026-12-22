//! Every pipeline of the renderer made at once, so that each of its shaders is compiled: for what keeps compiled
//! shaders ahead of a run (the shaders of Direct3D 12 that Elegance ships compiled), and for an app that wants the
//! compiling done before its first frame.

use crate::gpu::{
    Blit, Blur, GpuContext, GpuTimer, MipPipeline, PathMasks, QuadPipeline, TARGET_FORMAT,
    VideoTextures,
};

/// Makes each pipeline that the renderer draws with on the device of `context`, and lets go of them: what the
/// device and its pipeline cache keep of their shaders stays. A pipeline that is made for each format of target
/// is made for one, as its shaders are the same for all.
pub fn make_every_pipeline(context: &GpuContext) {
    elg_core::elg_zone!("make every pipeline");

    let quad = QuadPipeline::new(context);
    quad.make_every_pipeline(context);

    MipPipeline::new(context, &quad.image_layout);
    PathMasks::default().make_every_pipeline(context);
    Blur::default().make_every_pipeline(context, &quad.image_layout);
    Blit::default().make_pipeline(context, TARGET_FORMAT);
    VideoTextures::default().make_pipeline(context);
    GpuTimer::new(context);
}
