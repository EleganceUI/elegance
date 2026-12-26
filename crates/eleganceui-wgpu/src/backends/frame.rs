//! Shared producer-frame submission, queue-signal staging, GPU wait, refresh, and in-flight drop
//! management across the DX12, Metal, and Vulkan backends.

use super::scopes::Scopes;
use crate::backend::{Encode, SharedImage};
use crate::{Config, Error};
use eleganceui::NativeFrame;
use std::time::Duration;

/// How long the GPU is waited for to finish the work of a frame.
const WAIT: Duration = Duration::from_secs(5);

/// Standard `wgpu::TextureDescriptor` for a producer-owned shared frame texture.
pub(super) fn producer_texture_descriptor<'a>(
    config: &Config,
    view_formats: &'a [wgpu::TextureFormat],
) -> wgpu::TextureDescriptor<'a> {
    wgpu::TextureDescriptor {
        label: Some("eleganceui-wgpu image"),
        size: config.extent(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: config.format,
        usage: wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING,
        texture_binding_view_dimension: None,
        view_formats,
    }
}

/// Backend-specific operations plugged into [`ManagedFrame`].
pub(super) trait FrameOps: Send + 'static {
    /// RAII guard for a queue signal staged for the next submission.
    type Staged<'a>;

    fn device(&self) -> &wgpu::Device;
    fn queue(&self) -> &wgpu::Queue;
    fn texture(&self) -> &wgpu::Texture;
    fn size(&self) -> (u32, u32);
    fn format(&self) -> wgpu::TextureFormat;

    /// Optional texture usage state transitioned to at the end of the draw encoder.
    fn handover_state(&self) -> Option<wgpu::TextureUses> {
        None
    }

    /// Wraps the draw command buffer with any pre-/post-submission command buffers (e.g. Vulkan
    /// queue-family barriers).
    fn wrap_submission(
        &self,
        drawn: wgpu::CommandBuffer,
    ) -> Result<Vec<wgpu::CommandBuffer>, Error> {
        Ok(vec![drawn])
    }

    /// Stages the producer signal on the queue before submission. Returns `(guard, expected)` where
    /// `expected` is `true` when a signal was staged and must be consumed by the submission.
    fn stage_signal(&self) -> Result<(Self::Staged<'_>, bool), Error>;

    /// Removes any unconsumed staged signal and returns `true` when the submission consumed it.
    fn finish_staged(staged: Self::Staged<'_>) -> bool;

    /// Finalizes backend state after a non-refused submission and reports whether a GPU signal was
    /// attached (`true`) or CPU waiting is needed (`false`).
    fn on_submitted(&mut self, signalled: bool) -> Result<bool, Error>;

    /// Whether [`ManagedFrame::refresh`] must ensure the previous submission finished before
    /// calling [`renew`](Self::renew).
    fn wait_before_renew(&self) -> bool {
        false
    }

    /// Refreshes backend resources before reusing the frame for `config`.
    fn renew(&mut self, _config: &Config) -> Result<(), Error> {
        Ok(())
    }

    /// Builds the platform-specific [`NativeFrame`] payload handed to the renderer.
    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame>;

    /// Leaks GPU resources that may still be in flight when waiting fails during drop.
    fn leak_in_flight(&mut self);
}

/// Generic [`SharedImage`] driver shared by the DX12, Metal, and Vulkan backends.
pub(super) struct ManagedFrame<B: FrameOps> {
    ops: B,
    submitted: Option<wgpu::SubmissionIndex>,
    finished: bool,
}

impl<B: FrameOps> ManagedFrame<B> {
    pub(super) fn new(ops: B) -> Self {
        Self {
            ops,
            submitted: None,
            finished: false,
        }
    }
}

impl<B: FrameOps> SharedImage for ManagedFrame<B> {
    fn submit(&mut self, encode: &mut Encode<'_>) -> Result<bool, Error> {
        let device = self.ops.device().clone();
        let queue = self.ops.queue().clone();
        let scopes = Scopes::push(&device);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("eleganceui-wgpu frame"),
        });

        encode(&device, &mut encoder, self.ops.texture());

        if let Some(state) = self.ops.handover_state() {
            encoder.transition_resources(
                std::iter::empty(),
                std::iter::once(wgpu::TextureTransition {
                    texture: self.ops.texture(),
                    selector: None,
                    state,
                }),
            );
        }

        let drawn = encoder.finish();
        let buffers = self.ops.wrap_submission(drawn)?;
        let (staged, expected_signal) = self.ops.stage_signal()?;
        let index = queue.submit(buffers);
        let refused = index.is_none();
        let signalled = B::finish_staged(staged);

        // From here the GPU may use the texture, so it is waited for before it is freed.
        self.submitted = index;

        scopes.finish()?;

        if refused || (expected_signal && !signalled) {
            return Err(Error::Device("the submission was refused".into()));
        }

        self.ops.on_submitted(signalled)
    }

    fn wait(&mut self) -> Result<(), Error> {
        let Some(index) = self.submitted.clone() else {
            return Ok(());
        };
        let wait = wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(WAIT),
        };

        self.ops
            .device()
            .poll(wait)
            .map_err(|error| Error::Device(format!("waiting for the GPU: {error}")))?;

        self.finished = true;

        Ok(())
    }

    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame> {
        self.ops.payload(gpu_wait)
    }

    fn refresh(&mut self, config: &Config) -> bool {
        if (config.width, config.height) != self.ops.size() || config.format != self.ops.format() {
            return false;
        }

        if self.ops.wait_before_renew()
            && self.submitted.is_some()
            && !self.finished
            && self.wait().is_err()
        {
            return false;
        }

        if self.ops.renew(config).is_err() {
            return false;
        }

        self.submitted = None;
        self.finished = false;

        true
    }
}

impl<B: FrameOps> Drop for ManagedFrame<B> {
    fn drop(&mut self) {
        if self.submitted.is_some() && !self.finished && self.wait().is_err() {
            self.ops.leak_in_flight();
        }
    }
}
