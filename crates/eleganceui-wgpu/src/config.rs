//! How big the shared images are, and how many there may be.

use crate::Error;
use eleganceui::GpuImageOrigin;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub width: u32,
    pub height: u32,
    /// Which corner the first row of the frames is at.
    pub origin: GpuImageOrigin,
    /// `Bgra8Unorm` or `Rgba8Unorm`. The bytes of the colour hold sRGB-encoded values, with straight
    /// alpha.
    pub format: wgpu::TextureFormat,
    /// The frames that exist at once: the one that is shown, those the producer is making, those
    /// the renderer has not yet given back, and those that are quarantined.
    pub max_frames: usize,
}

impl Config {
    /// A supported format, and a size and a budget that are not zero.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        let format = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
        );

        if self.width == 0 || self.height == 0 || self.max_frames == 0 || !format {
            return Err(Error::InvalidConfig);
        }

        Ok(())
    }

    /// Whether the size is one a device with this limit makes.
    pub(crate) fn fits(&self, max_dimension: u32) -> bool {
        self.width <= max_dimension && self.height <= max_dimension
    }

    pub(crate) fn extent(&self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: 1,
        }
    }

    /// The format as the renderer of Elegance names it.
    pub(crate) fn frame_format(&self) -> eleganceui::GpuImageFormat {
        if self.format == wgpu::TextureFormat::Bgra8Unorm {
            eleganceui::GpuImageFormat::Bgra8
        } else {
            eleganceui::GpuImageFormat::Rgba8
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Config {
        Config {
            width: 16,
            height: 16,
            origin: GpuImageOrigin::TopLeft,
            format: wgpu::TextureFormat::Rgba8Unorm,
            max_frames: 2,
        }
    }

    #[test]
    fn a_size_a_budget_or_a_format_that_cannot_be_is_refused() {
        assert!(valid().validate().is_ok());
        assert!(
            Config {
                format: wgpu::TextureFormat::Bgra8Unorm,
                ..valid()
            }
            .validate()
            .is_ok()
        );

        let wrong = [
            Config {
                width: 0,
                ..valid()
            },
            Config {
                height: 0,
                ..valid()
            },
            Config {
                max_frames: 0,
                ..valid()
            },
            Config {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                ..valid()
            },
        ];

        for config in wrong {
            assert!(matches!(config.validate(), Err(Error::InvalidConfig)));
        }
    }

    #[test]
    fn a_size_is_checked_against_the_limit_of_the_device() {
        assert!(valid().fits(16));
        assert!(!valid().fits(15));
    }
}
