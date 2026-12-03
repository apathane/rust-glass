//! Embedded host: rust-glass drawing into a surface owned by someone else,
//! such as a Wayland layer-shell surface. The caller runs its own event loop,
//! gathers [`Event`]s and calls [`Embedded::frame`] when a frame is due.

use crate::app::{App, FrameInfo, FrameTimes, Peaks, run_ui};
use crate::context::{Context, Waker};
use crate::geometry::vec2;
use crate::gpu::{Gpu, Renderer};
use crate::input::Event;

/// A rust-glass UI drawn into a caller-owned `wgpu::Surface`.
pub struct Embedded {
    /// The UI context: theme, quality and app-facing state.
    pub ctx: Context,
    gpu: Gpu,
    renderer: Renderer,
    format: wgpu::TextureFormat,
    time: f64,
    /// Timings of the last frame.
    pub info: FrameInfo,
    peaks: Peaks,
}

/// Picks the surface format the window host uses.
fn pick_format(caps: &wgpu::SurfaceCapabilities) -> wgpu::TextureFormat {
    caps.formats
        .iter()
        .copied()
        .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
        .unwrap_or(caps.formats[0])
}

impl Embedded {
    /// The instance to create surfaces with before calling [`Embedded::new`].
    pub fn instance() -> wgpu::Instance {
        Gpu::instance()
    }

    /// Sets up the device for `surface`. One `Embedded` can draw to several
    /// surfaces made from the same instance, if they share a format.
    pub fn new(instance: wgpu::Instance, surface: &wgpu::Surface<'_>, low_power: bool) -> Result<Self, String> {
        let gpu = Gpu::new(instance, Some(surface), low_power)?;
        let format = pick_format(&surface.get_capabilities(&gpu.adapter));
        let renderer = Renderer::new(&gpu, format);
        log::info!("rendering on {}", gpu.describe());
        Ok(Self {
            ctx: Context::new(),
            gpu,
            renderer,
            format,
            time: 0.0,
            info: FrameInfo::default(),
            peaks: Peaks::default(),
        })
    }

    /// Configures `surface` for this device at `width` x `height` pixels.
    pub fn configure(&self, surface: &wgpu::Surface<'_>, width: u32, height: u32) {
        let mut config = surface
            .get_default_config(&self.gpu.adapter, width.max(1), height.max(1))
            .expect("surface not supported by the adapter");
        config.format = self.format;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.alpha_mode = surface
            .get_capabilities(&self.gpu.adapter)
            .alpha_modes
            .iter()
            .copied()
            .find(|m| *m == wgpu::CompositeAlphaMode::PreMultiplied)
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);
        config.desired_maximum_frame_latency = 1;
        log::info!("surface alpha {:?} of {:?}", config.alpha_mode, surface.get_capabilities(&self.gpu.adapter).alpha_modes);
        surface.configure(&self.gpu.device, &config);
    }

    /// The adapter in use, for logs.
    pub fn describe(&self) -> String {
        self.gpu.describe()
    }

    /// Called from any thread when the UI wants a new frame (animation,
    /// [`Context::request_repaint`]).
    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.ctx.set_waker(Waker(std::sync::Arc::new(wake)));
    }

    /// Whether the UI wants another frame right away (animating).
    pub fn wants_repaint(&self) -> bool {
        self.ctx.wants_repaint()
    }

    /// Seconds (on the `time` clock passed to [`Embedded::frame`]) at which
    /// the UI wants a frame, if it scheduled one.
    pub fn repaint_deadline(&self) -> Option<f64> {
        self.ctx.repaint_deadline()
    }

    /// Runs the UI and draws it into `surface`. `time` is seconds since start.
    /// Returns false when the surface had to be reconfigured and the frame was
    /// skipped.
    pub fn frame(
        &mut self,
        app: &mut dyn App,
        surface: &wgpu::Surface<'_>,
        width: u32,
        height: u32,
        ppp: f32,
        time: f64,
        events: &[Event],
    ) -> bool {
        let interval = ((time - self.time) * 1000.0) as f32;
        self.time = time;
        let size = vec2(width as f32, height as f32) / ppp;
        let t0 = std::time::Instant::now();
        run_ui(&mut self.ctx, app, &self.info, size, ppp, time, events);
        let ui_ms = t0.elapsed().as_secs_f32() * 1000.0;
        for u in self.ctx.uploads.drain(..) {
            self.renderer.add_image(u.w, u.h, &u.rgba);
        }
        for id in self.ctx.removed_images.drain(..) {
            self.renderer.remove_image(id);
        }
        self.renderer.upload_atlas(&mut self.ctx.text);
        use wgpu::CurrentSurfaceTexture as C;
        let frame = match surface.get_current_texture() {
            C::Success(t) | C::Suboptimal(t) => t,
            _ => {
                self.configure(surface, width, height);
                return false;
            }
        };
        let t1 = std::time::Instant::now();
        let view = frame.texture.create_view(&Default::default());
        self.renderer.render(&self.ctx.paint.data, &view, width, height);
        self.gpu.queue.present(frame);
        let encode_ms = t1.elapsed().as_secs_f32() * 1000.0;
        if let Some(stats) = Some(self.renderer.poll_stats()) {
            self.ctx.apply_stats(stats);
        }
        self.info.ui_ms = ui_ms;
        self.info.encode_ms = encode_ms;
        self.info.gpu = self.renderer.frame_stats;
        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        true
    }
}
