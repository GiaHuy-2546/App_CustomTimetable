use gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod};
use image::imageops::FilterType;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

/// Ultra-low-RAM animated GIF / static image streamer.
/// Decodes only ONE frame at a time from disk into a single canvas,
/// then scales directly to target display size (reducing a 234-frame 800x599 GIF
/// from ~450 MB in RAM down to ~2.5 MB).
pub struct MediaStreamer {
    path: PathBuf,
    target_w: u32,
    target_h: u32,
    flip_h: bool,
    source_w: u32,
    source_h: u32,
    is_animated: bool,
    /// Current scaled frame in straight RGBA (target_w * target_h * 4)
    pub current_rgba: Vec<u8>,
    pub current_delay_ms: u32,
    gif_state: Option<GifState>,
}

struct GifState {
    decoder: Decoder<BufReader<File>>,
    screen_w: usize,
    screen_h: usize,
    canvas: Vec<u8>,       // RGBA screen_w * screen_h * 4
    prev_canvas: Vec<u8>,  // allocated lazily only if DisposalMethod::Previous is used
    pending_disposal: DisposalMethod,
    prev_rect: (usize, usize, usize, usize),
}

impl MediaStreamer {
    pub fn open(path: &Path, target_w: u32, target_h: u32, flip_h: bool) -> Result<Self, String> {
        let target_w = target_w.max(1);
        let target_h = target_h.max(1);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if ext == "gif" {
            let mut state = open_gif_decoder(path)?;
            let sw = state.screen_w as u32;
            let sh = state.screen_h as u32;
            let mut current_rgba = vec![0u8; (target_w * target_h * 4) as usize];
            let delay = decode_next_gif_frame(
                &mut state,
                path,
                &mut current_rgba,
                target_w,
                target_h,
                flip_h,
            )?;
            Ok(Self {
                path: path.to_path_buf(),
                target_w,
                target_h,
                flip_h,
                source_w: sw,
                source_h: sh,
                is_animated: true,
                current_rgba,
                current_delay_ms: delay,
                gif_state: Some(state),
            })
        } else {
            let img = image::open(path).map_err(|e| format!("Không mở được ảnh: {e}"))?;
            let sw = img.width();
            let sh = img.height();
            let mut rgba = img.to_rgba8();
            if flip_h {
                image::imageops::flip_horizontal_in_place(&mut rgba);
            }
            let resized = if rgba.width() != target_w || rgba.height() != target_h {
                image::imageops::resize(&rgba, target_w, target_h, FilterType::Lanczos3)
            } else {
                rgba
            };
            Ok(Self {
                path: path.to_path_buf(),
                target_w,
                target_h,
                flip_h,
                source_w: sw,
                source_h: sh,
                is_animated: false,
                current_rgba: resized.into_raw(),
                current_delay_ms: 1000,
                gif_state: None,
            })
        }
    }

    pub fn is_animated(&self) -> bool {
        self.is_animated
    }

    pub fn source_dimensions(&self) -> (u32, u32) {
        (self.source_w, self.source_h)
    }

    pub fn target_dimensions(&self) -> (u32, u32) {
        (self.target_w, self.target_h)
    }

    /// Advances to the next animation frame (returns false if static image).
    pub fn next_frame(&mut self) -> bool {
        let Some(state) = self.gif_state.as_mut() else {
            return false;
        };
        match decode_next_gif_frame(
            state,
            &self.path,
            &mut self.current_rgba,
            self.target_w,
            self.target_h,
            self.flip_h,
        ) {
            Ok(delay) => {
                self.current_delay_ms = delay;
                true
            }
            Err(_) => false,
        }
    }
}

fn open_gif_decoder(path: &Path) -> Result<GifState, String> {
    let file = File::open(path).map_err(|e| format!("Không mở được GIF: {e}"))?;
    let reader = BufReader::with_capacity(64 * 1024, file);
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    let decoder = opts
        .read_info(reader)
        .map_err(|e| format!("Lỗi đọc header GIF: {e}"))?;
    let screen_w = (decoder.width() as usize).max(1);
    let screen_h = (decoder.height() as usize).max(1);
    Ok(GifState {
        decoder,
        screen_w,
        screen_h,
        canvas: vec![0u8; screen_w * screen_h * 4],
        prev_canvas: Vec::new(),
        pending_disposal: DisposalMethod::Keep,
        prev_rect: (0, 0, 0, 0),
    })
}

fn decode_next_gif_frame(
    state: &mut GifState,
    path: &Path,
    out_rgba: &mut [u8],
    target_w: u32,
    target_h: u32,
    flip_h: bool,
) -> Result<u32, String> {
    let maybe_frame = state
        .decoder
        .read_next_frame()
        .map_err(|e| format!("Lỗi giải mã frame GIF: {e}"))?;

    let frame = match maybe_frame {
        Some(f) => f,
        None => {
            // Rewind to frame 0 seamlessly
            let fresh = open_gif_decoder(path)?;
            *state = fresh;
            match state
                .decoder
                .read_next_frame()
                .map_err(|e| format!("Lỗi lặp lại GIF: {e}"))?
            {
                Some(f) => f,
                None => return Ok(100),
            }
        }
    };

    // 1. Apply previous frame's disposal method
    match state.pending_disposal {
        DisposalMethod::Background => {
            let (px, py, pw, ph) = state.prev_rect;
            let x_end = (px + pw).min(state.screen_w);
            let y_end = (py + ph).min(state.screen_h);
            for y in py..y_end {
                let row_start = (y * state.screen_w + px) * 4;
                let row_end = (y * state.screen_w + x_end) * 4;
                state.canvas[row_start..row_end].fill(0);
            }
        }
        DisposalMethod::Previous => {
            if state.prev_canvas.len() == state.canvas.len() {
                state.canvas.copy_from_slice(&state.prev_canvas);
            }
        }
        DisposalMethod::Keep | DisposalMethod::Any => {}
    }

    // 2. If THIS frame asks for Previous disposal, snapshot canvas before drawing
    if frame.dispose == DisposalMethod::Previous {
        if state.prev_canvas.len() != state.canvas.len() {
            state.prev_canvas = vec![0u8; state.canvas.len()];
        }
        state.prev_canvas.copy_from_slice(&state.canvas);
    }

    // 3. Composite frame onto canvas
    let fx = frame.left as usize;
    let fy = frame.top as usize;
    let fw = frame.width as usize;
    let fh = frame.height as usize;
    let buf = &frame.buffer;

    let copy_h = fh.min(state.screen_h.saturating_sub(fy));
    let copy_w = fw.min(state.screen_w.saturating_sub(fx));
    for row in 0..copy_h {
        let src_row = row * fw * 4;
        let dst_row = ((fy + row) * state.screen_w + fx) * 4;
        for col in 0..copy_w {
            let si = src_row + col * 4;
            let a = buf[si + 3];
            if a != 0 {
                let di = dst_row + col * 4;
                state.canvas[di] = buf[si];
                state.canvas[di + 1] = buf[si + 1];
                state.canvas[di + 2] = buf[si + 2];
                state.canvas[di + 3] = a;
            }
        }
    }

    state.pending_disposal = frame.dispose;
    state.prev_rect = (fx, fy, fw, fh);

    // 4. Fast bilinear downscale + optional horizontal flip directly into out_rgba
    scale_rgba_bilinear(
        &state.canvas,
        state.screen_w,
        state.screen_h,
        out_rgba,
        target_w as usize,
        target_h as usize,
        flip_h,
    );

    // GIF frame delay is in centiseconds (10ms units); delay 0/1 -> 100ms standard
    let delay_ms = if frame.delay <= 1 {
        100
    } else {
        (frame.delay as u32) * 10
    };
    Ok(delay_ms.max(20))
}

fn scale_rgba_bilinear(
    src: &[u8],
    sw: usize,
    sh: usize,
    dst: &mut [u8],
    dw: usize,
    dh: usize,
    flip_h: bool,
) {
    if sw == dw && sh == dh && !flip_h {
        dst.copy_from_slice(src);
        return;
    }
    let scale_x = sw as f32 / dw as f32;
    let scale_y = sh as f32 / dh as f32;

    for dy in 0..dh {
        let sy_f = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy_f as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy_f - y0 as f32;
        let fy_inv = 1.0 - fy;

        for dx in 0..dw {
            let sample_dx = if flip_h { dw - 1 - dx } else { dx };
            let sx_f = ((sample_dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx_f as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx_f - x0 as f32;
            let fx_inv = 1.0 - fx;

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;

            let w00 = fx_inv * fy_inv;
            let w10 = fx * fy_inv;
            let w01 = fx_inv * fy;
            let w11 = fx * fy;

            // Premultiplied interpolation prevents dark fringes around transparent edges
            let a00 = src[i00 + 3] as f32;
            let a10 = src[i10 + 3] as f32;
            let a01 = src[i01 + 3] as f32;
            let a11 = src[i11 + 3] as f32;

            let a = a00 * w00 + a10 * w10 + a01 * w01 + a11 * w11;
            let di = (dy * dw + dx) * 4;
            if a < 1.0 {
                dst[di] = 0;
                dst[di + 1] = 0;
                dst[di + 2] = 0;
                dst[di + 3] = 0;
            } else {
                let r = (src[i00] as f32 * a00 * w00
                    + src[i10] as f32 * a10 * w10
                    + src[i01] as f32 * a01 * w01
                    + src[i11] as f32 * a11 * w11)
                    / a;
                let g = (src[i00 + 1] as f32 * a00 * w00
                    + src[i10 + 1] as f32 * a10 * w10
                    + src[i01 + 1] as f32 * a01 * w01
                    + src[i11 + 1] as f32 * a11 * w11)
                    / a;
                let b = (src[i00 + 2] as f32 * a00 * w00
                    + src[i10 + 2] as f32 * a10 * w10
                    + src[i01 + 2] as f32 * a01 * w01
                    + src[i11 + 2] as f32 * a11 * w11)
                    / a;
                dst[di] = r.round().clamp(0.0, 255.0) as u8;
                dst[di + 1] = g.round().clamp(0.0, 255.0) as u8;
                dst[di + 2] = b.round().clamp(0.0, 255.0) as u8;
                dst[di + 3] = a.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}
