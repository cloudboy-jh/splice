use crate::config::Camera as CameraParams;

#[derive(Debug, Clone, Copy)]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

struct Spring {
    value: f64,
    velocity: f64,
}

impl Spring {
    fn new(value: f64) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    fn step(&mut self, target: f64, stiffness: f64, damping: f64, mass: f64, dt: f64) {
        let accel = (stiffness * (target - self.value) - damping * self.velocity) / mass;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;
    }
}

pub struct Camera {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
    scale: Spring,
    x: Spring,
    y: Spring,
    src_w: f64,
    src_h: f64,
}

impl Camera {
    pub fn new(src_w: u32, src_h: u32, params: &CameraParams) -> Self {
        let (w, h) = (src_w as f64, src_h as f64);
        Self {
            stiffness: params.stiffness,
            damping: params.damping,
            mass: params.mass,
            scale: Spring::new(1.0),
            x: Spring::new(w / 2.0),
            y: Spring::new(h / 2.0),
            src_w: w,
            src_h: h,
        }
    }

    pub fn snap(&mut self, scale: f64, x: Option<f64>, y: Option<f64>) {
        self.scale.value = scale;
        self.scale.velocity = 0.0;
        self.x.value = x.unwrap_or(self.src_w / 2.0);
        self.x.velocity = 0.0;
        self.y.value = y.unwrap_or(self.src_h / 2.0);
        self.y.velocity = 0.0;
    }

    /// Advances the spring toward the target, using fixed substeps so the
    /// trajectory depends only on elapsed time, never on the output fps.
    pub fn advance(&mut self, dt: f64, scale: f64, x: Option<f64>, y: Option<f64>) {
        let target_x = x.unwrap_or(self.src_w / 2.0);
        let target_y = y.unwrap_or(self.src_h / 2.0);
        let substep = 1.0 / 480.0;
        let mut remaining = dt.max(0.0);
        while remaining > 0.0 {
            let step = remaining.min(substep);
            self.scale
                .step(scale, self.stiffness, self.damping, self.mass, step);
            self.x
                .step(target_x, self.stiffness, self.damping, self.mass, step);
            self.y
                .step(target_y, self.stiffness, self.damping, self.mass, step);
            remaining -= step;
        }
        self.scale.value = self.scale.value.max(1.0);
    }

    pub fn crop(&self, out_w: u32, out_h: u32) -> Crop {
        let out_aspect = out_w as f64 / out_h as f64;
        let scale = self.scale.value.max(1.0);
        let mut crop_w = self.src_w / scale;
        let mut crop_h = crop_w / out_aspect;
        if crop_h > self.src_h {
            crop_h = self.src_h;
            crop_w = crop_h * out_aspect;
        }
        crop_w = crop_w.min(self.src_w);
        crop_h = crop_h.min(self.src_h);
        let left = (self.x.value - crop_w / 2.0).clamp(0.0, self.src_w - crop_w);
        let top = (self.y.value - crop_h / 2.0).clamp(0.0, self.src_h - crop_h);
        Crop {
            left,
            top,
            width: crop_w,
            height: crop_h,
        }
    }
}
