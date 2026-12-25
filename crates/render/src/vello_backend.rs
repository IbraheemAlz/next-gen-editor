//! Vello (WebGPU) backend — encodes a `DisplayList` into a `vello::Scene` and
//! presents it through a `wgpu` surface (PHASE_3_RENDER_RTL.md §9.2).
//!
//! Phase 3 P3-4: the full plumbing is implemented and made reachable so the
//! linker retains the `wgpu` + `vello` stack (revealing the true WASM size).
//! Canvas2D remains the active render path — `VelloRenderer` is constructed
//! only via `Engine::init_vello`, which the worker does not call yet.

use crate::path;
use crate::scene::{DisplayCmd, DisplayList};
use kurbo::{Affine, Stroke};
use peniko::{Color, Fill, FontData, StyleRef};
use std::sync::Arc;
use text_pipeline::LoadedFont;
use vello::util::{RenderContext, RenderSurface};
use vello::{AaConfig, Glyph, RenderParams, Renderer, Scene};

/// Shear factor for faux italic — mirrors `render::synth::SHEAR` (Sprint 6),
/// applied via Vello's `glyph_transform` so each glyph shape leans right.
const FAUX_ITALIC_SHEAR: f64 = 0.22;

/// Faux-bold x offset as a fraction of `px_size`. A small second draw on top
/// of the glyphs approximates the alpha-mask dilation that the Canvas2D path
/// does via `render::synth::embolden` (Sprint 6) — Vello has no real bold face
/// to switch to.
const FAUX_BOLD_DX_FRAC: f32 = 0.04;

/// Encode a slice of `DisplayCmd`s into a `vello::Scene`.
///
/// `resolve_font` maps a `FontId` to its `LoadedFont`. Vello does its own
/// GPU-side glyph caching, so there is no `GlyphAtlas` on this path.
pub fn render_vello(
    scene: &mut Scene,
    cmds: &[DisplayCmd],
    resolve_font: impl Fn(&str) -> Option<Arc<LoadedFont>>,
) {
    let mut transform = Affine::IDENTITY;
    let mut transform_stack: Vec<Affine> = Vec::new();
    let mut clip_depth: u32 = 0;

    for cmd in cmds {
        match cmd {
            DisplayCmd::FillRect { rect, paint } => {
                scene.fill(Fill::NonZero, transform, &paint.brush, None, rect);
            }
            DisplayCmd::StrokeRect { rect, paint, width } => {
                scene.stroke(&Stroke::new(*width), transform, &paint.brush, None, rect);
            }
            DisplayCmd::DrawGlyphRun(run) => {
                let Some(face) = resolve_font(&run.font) else {
                    continue;
                };
                let font = font_data(face.shared_data());
                /* Vello has no real Bold / Italic face wired here, so faux
                synthesis matches what the Canvas2D backend does via
                `render::synth` (Sprint 6): a per-glyph skew for italic + a
                second offset pass for bold. */
                let contour = run.contour.map(Stroke::new);
                let shape = |fill: Fill| match &contour {
                    Some(line) => StyleRef::Stroke(line),
                    None => StyleRef::Fill(fill),
                };
                let slant = run
                    .faux_italic
                    .then(|| Affine::skew(FAUX_ITALIC_SHEAR, 0.0));
                /* Issue #855 — `<w:w>` stretches the glyph, not its place. */
                let glyph_xform = if run.x_scale == 1.0 {
                    slant
                } else {
                    let stretch = Affine::scale_non_uniform(f64::from(run.x_scale), 1.0);
                    Some(stretch * slant.unwrap_or(Affine::IDENTITY))
                };
                scene
                    .draw_glyphs(&font)
                    .normalized_coords(face.coords())
                    .font_size(run.px_size)
                    .transform(transform)
                    .glyph_transform(glyph_xform)
                    .brush(&run.paint.brush)
                    .draw(
                        shape(Fill::NonZero),
                        run.glyphs.iter().map(|g| Glyph {
                            id: u32::from(g.glyph_id),
                            x: g.x as f32,
                            y: g.y as f32,
                        }),
                    );
                if run.faux_bold {
                    let dx = run.px_size * FAUX_BOLD_DX_FRAC;
                    scene
                        .draw_glyphs(&font)
                        .normalized_coords(face.coords())
                        .font_size(run.px_size)
                        .transform(transform)
                        .glyph_transform(glyph_xform)
                        .brush(&run.paint.brush)
                        .draw(
                            Fill::NonZero,
                            run.glyphs.iter().map(|g| Glyph {
                                id: u32::from(g.glyph_id),
                                x: g.x as f32 + dx,
                                y: g.y as f32,
                            }),
                        );
                }
            }
            DisplayCmd::DrawPageCard { rect, color } => {
                /* UI polish — Vello has no built-in CSS-style shadow
                primitive; paint the white page only. The full shadow
                ships with the Vello activation (BACKLOG #4); Canvas2D
                is the active renderer until then. */
                let paper = peniko::Brush::Solid(*color);
                scene.fill(Fill::NonZero, transform, &paper, None, rect);
            }
            DisplayCmd::DrawImage {
                rect,
                media_key: _,
                crop: _,
                washout,
            } => {
                /* Phase 7 — Vello path paints a placeholder rectangle.
                Issue #191 — the picture's FRAME, turned by the transform
                around this command; a crop shows nothing here.
                Full image decoding through Vello's `Image` resource
                ships with the dedicated Vello-renderer activation
                (BACKLOG #4); the placeholder keeps the layout footprint
                correct on the WebGPU path. */
                let grey = if *washout { 0xf5 } else { 0xdd };
                let placeholder = peniko::Color::from_rgba8(grey, grey, grey, 0xff);
                scene.fill(Fill::NonZero, transform, placeholder, None, rect);
            }
            DisplayCmd::DrawPath { item, at } => {
                /* `None` also for an item with a non-finite number: Vello's
                encoder must never see one. */
                if path::painted_rect(item, *at).is_none() {
                    continue;
                }
                let xf = transform * path::placed(item, *at);
                let shape = path::bez_path(&item.path);
                if let Some(fill) = item.visible_fill() {
                    let (brush, map) = path::brush(fill);
                    scene.fill(path::fill_rule(item), xf, &brush, map, &shape);
                }
                if let Some(s) = item.visible_stroke() {
                    let (brush, map) = path::brush(&s.paint);
                    scene.stroke(&path::stroke_style(item, s), xf, &brush, map, &shape);
                }
            }
            DisplayCmd::PushTransform(affine) => {
                transform_stack.push(transform);
                transform *= *affine;
            }
            DisplayCmd::PopTransform => {
                transform = transform_stack.pop().unwrap_or(Affine::IDENTITY);
            }
            DisplayCmd::PushClip { rect } => {
                scene.push_layer(Fill::NonZero, peniko::Mix::Normal, 1.0, transform, rect);
                clip_depth += 1;
            }
            DisplayCmd::PushClipPath { item, at } => {
                let (outline, _) = path::clip_outline(item, *at);
                let rule = path::fill_rule(item);
                scene.push_layer(rule, peniko::Mix::Normal, 1.0, transform, &outline);
                clip_depth += 1;
            }
            DisplayCmd::PopClip => {
                if clip_depth > 0 {
                    clip_depth -= 1;
                    scene.pop_layer();
                }
            }
        }
    }
}

/// Wrap the bytes of a font as a [`peniko::FontData`] for the Vello glyph
/// path: shared with the font, never copied.
fn font_data(bytes: Arc<Vec<u8>>) -> FontData {
    FontData::new(peniko::Blob::new(bytes), 0)
}

/// A persistent WebGPU device + Vello renderer bound to one `OffscreenCanvas`.
///
/// P3-4: this exists to make the `wgpu` + `vello` GPU stack reachable so the
/// linker retains it and the true WASM size is observable. Canvas2D stays the
/// active render path; `Engine::init_vello` is the reachability root and is
/// not called from the worker yet.
///
/// Built on `vello::util::{RenderContext, RenderSurface}`: Vello renders via a
/// compute shader into an intermediate `Rgba8Unorm` texture, then blits that to
/// the surface with `wgpu::util::TextureBlitter` — the surface texture cannot
/// be bound as a compute-shader storage target.
pub struct VelloRenderer {
    context: RenderContext,
    surface: RenderSurface<'static>,
    renderer: Renderer,
    scene: Scene,
}

impl VelloRenderer {
    /// Set up a WebGPU surface + device + Vello renderer for `canvas`.
    /// WebGPU-surface creation is wasm-only.
    #[cfg(target_arch = "wasm32")]
    pub async fn new(canvas: web_sys::OffscreenCanvas) -> Result<Self, String> {
        let width = canvas.width();
        let height = canvas.height();
        let mut context = RenderContext::new();
        let surface = context
            .create_surface(
                wgpu::SurfaceTarget::OffscreenCanvas(canvas),
                width,
                height,
                wgpu::PresentMode::AutoVsync,
            )
            .await
            .map_err(|e| format!("create_surface failed: {e:?}"))?;
        let renderer = Renderer::new(
            &context.devices[surface.dev_id].device,
            vello::RendererOptions::default(),
        )
        .map_err(|e| format!("vello::Renderer::new failed: {e:?}"))?;
        Ok(Self {
            context,
            surface,
            renderer,
            scene: Scene::new(),
        })
    }

    /// Reconfigure the surface for a new target size. No-op when the
    /// size already matches (or is degenerate). Issue #54 follow-on:
    /// the surface used to be frozen at its INIT-time dimensions, so a
    /// post-boot DPR / zoom change rendered cropped into a stale-sized
    /// surface with no way back.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if self.surface.config.width == width && self.surface.config.height == height {
            return;
        }
        self.context
            .resize_surface(&mut self.surface, width, height);
    }

    /// Encode `list` into the scene, render it to the intermediate texture, and
    /// blit the result onto the surface.
    ///
    /// Issue #54 — a dropped present is NOT an error. wgpu documents
    /// `Timeout` / `Occluded` as "skip this frame and try again" and
    /// `Outdated` / `Lost` as "reconfigure and retry"; the old code
    /// collapsed all four into a hard `Err`. On the WebGPU backend
    /// surface acquisition effectively always succeeds (the compositor
    /// drops frames downstream instead), so these arms mostly harden a
    /// future native/desktop embedding — the shell's post-boot-overlay
    /// settle repaint in `App.tsx` is the fix that makes the FIRST
    /// visible frame reliable in the browser.
    pub fn render(
        &mut self,
        list: &DisplayList,
        resolve_font: impl Fn(&str) -> Option<Arc<LoadedFont>>,
    ) -> Result<(), String> {
        self.scene.reset();
        render_vello(&mut self.scene, &list.cmds, resolve_font);

        let device_handle = &self.context.devices[self.surface.dev_id];
        let params = RenderParams {
            base_color: Color::from_rgba8(0xff, 0xff, 0xff, 0xff),
            width: self.surface.config.width,
            height: self.surface.config.height,
            antialiasing_method: AaConfig::Area,
        };
        self.renderer
            .render_to_texture(
                &device_handle.device,
                &device_handle.queue,
                &self.scene,
                &self.surface.target_view,
                &params,
            )
            .map_err(|e| format!("render_to_texture failed: {e:?}"))?;

        let surface_texture = match self.surface.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                /* Skip the present; the scene rendered fine and the
                next paint (the shell schedules a post-boot settle
                repaint) presents it. */
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                /* Reconfigure the surface (NOT `resize_surface` — that
                would recreate the intermediate target texture and
                throw away the frame just rendered into it) and retry
                once; still not presentable → skip, next paint retries. */
                self.context.configure_surface(&self.surface);
                match self.surface.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(tex)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
                    _ => return Ok(()),
                }
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("get_current_texture: validation error".to_string());
            }
        };
        let target_view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device_handle
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.surface.blitter.copy(
            &device_handle.device,
            &mut encoder,
            &self.surface.target_view,
            &target_view,
        );
        device_handle.queue.submit([encoder.finish()]);
        surface_texture.present();
        Ok(())
    }
}
