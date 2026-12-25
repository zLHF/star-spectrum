import type { AppConfig, SpectrumFrame } from "../types";
import { hexToRgb, lerpRgb, rgbaString, type RgbColor } from "../utils/color";

interface Particle {
  active: boolean;
  x: number; // normalized 0..1 of logical drawing width
  y: number; // pixels above baseline
  vx: number; // px/sec
  vy: number; // px/sec (positive = upward drift)
  life: number;
  maxLife: number;
  size: number;
  freqRatio: number;
}

const MAX_PARTICLE_POOL = 420;

export class SpectrumVisualizer {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  private config: AppConfig;
  private width = 960;
  private height = 240;
  private dpr = 1;

  private targetBars: Float32Array = new Float32Array(128);
  private displayBars: Float32Array = new Float32Array(128);
  private peakCaps: Float32Array = new Float32Array(128);
  private peakHold: Float32Array = new Float32Array(128);
  private lastEnergy: Float32Array = new Float32Array(128);
  private spawnAccumulator = 0;

  private particles: Particle[] = [];
  private activeParticleCount = 0;

  // Cached parsed colors (updated immediately on config change)
  private cBarPrimary: RgbColor = { r: 34, g: 211, b: 238 };
  private cBarSecondary: RgbColor = { r: 59, g: 130, b: 246 };
  private cBarPeak: RgbColor = { r: 248, g: 250, b: 252 };
  private cParticleSolid: RgbColor = { r: 103, g: 232, b: 249 };
  private cParticleStart: RgbColor = { r: 103, g: 232, b: 249 };
  private cParticleEnd: RgbColor = { r: 168, g: 85, b: 247 };
  private cBg: RgbColor = { r: 9, g: 12, b: 18 };
  private cClock: RgbColor = { r: 226, g: 232, b: 240 };

  private rafId: number | null = null;
  private lastFrameTime = 0;
  private resizeObserver: ResizeObserver;
  private destroyed = false;

  constructor(canvas: HTMLCanvasElement, initialConfig: AppConfig) {
    this.canvas = canvas;
    const ctx = canvas.getContext("2d", { alpha: true });
    if (!ctx) throw new Error("Failed to acquire Canvas 2D context");
    this.ctx = ctx;
    this.config = initialConfig;
    this.refreshColors();

    for (let i = 0; i < MAX_PARTICLE_POOL; i++) {
      this.particles.push({
        active: false,
        x: 0,
        y: 0,
        vx: 0,
        vy: 0,
        life: 0,
        maxLife: 1,
        size: 2,
        freqRatio: 0,
      });
    }

    this.resize();
    this.resizeObserver = new ResizeObserver(() => this.resize());
    this.resizeObserver.observe(canvas);

    document.addEventListener("visibilitychange", this.handleVisibility);
    this.startLoop();
  }

  public updateConfig(next: AppConfig): void {
    this.config = next;
    this.refreshColors();
  }

  public pushFrame(frame: SpectrumFrame): void {
    const count = Math.min(frame.bars.length, 128);
    for (let i = 0; i < count; i++) {
      const v = frame.bars[i];
      this.targetBars[i] = Number.isFinite(v) ? Math.max(0, Math.min(1, v)) : 0;
    }
    for (let i = count; i < 128; i++) {
      this.targetBars[i] = 0;
    }
  }

  public destroy(): void {
    this.destroyed = true;
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.resizeObserver.disconnect();
    document.removeEventListener("visibilitychange", this.handleVisibility);
  }

  private handleVisibility = (): void => {
    if (document.hidden) {
      if (this.rafId !== null) {
        cancelAnimationFrame(this.rafId);
        this.rafId = null;
      }
    } else if (!this.destroyed && this.rafId === null) {
      this.lastFrameTime = performance.now();
      this.startLoop();
    }
  };

  private refreshColors(): void {
    const c = this.config.colors;
    this.cBarPrimary = hexToRgb(c.bar_primary, { r: 34, g: 211, b: 238 });
    this.cBarSecondary = hexToRgb(c.bar_secondary, { r: 59, g: 130, b: 246 });
    this.cBarPeak = hexToRgb(c.bar_peak_highlight, { r: 248, g: 250, b: 252 });
    this.cParticleSolid = hexToRgb(c.particle_color, { r: 103, g: 232, b: 249 });
    this.cParticleStart = hexToRgb(c.particle_gradient_start, { r: 103, g: 232, b: 249 });
    this.cParticleEnd = hexToRgb(c.particle_gradient_end, { r: 168, g: 85, b: 247 });
    this.cBg = hexToRgb(c.background_color, { r: 9, g: 12, b: 18 });
    this.cClock = hexToRgb(this.config.clock.color, { r: 226, g: 232, b: 240 });
  }

  private resize(): void {
    const rect = this.canvas.getBoundingClientRect();
    const w = Math.max(1, Math.round(rect.width));
    const h = Math.max(1, Math.round(rect.height));
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    this.width = w;
    this.height = h;
    this.dpr = dpr;
    this.canvas.width = Math.round(w * dpr);
    this.canvas.height = Math.round(h * dpr);
  }

  private startLoop(): void {
    this.lastFrameTime = performance.now();
    const tick = (now: number) => {
      if (this.destroyed || document.hidden) {
        this.rafId = null;
        return;
      }
      const rawDt = (now - this.lastFrameTime) / 1000;
      this.lastFrameTime = now;
      const dt = Math.min(0.05, Math.max(0.001, rawDt));

      this.update(dt);
      this.render();
      this.rafId = requestAnimationFrame(tick);
    };
    this.rafId = requestAnimationFrame(tick);
  }

  private update(dt: number): void {
    const eff = this.config.effects;
    const barCount = Math.max(16, Math.min(128, eff.bar_count));
    const decayRate = eff.decay_speed * 0.95; // normalized height / sec
    const peakGravity = eff.decay_speed * 0.58;
    const maxParticles = Math.max(0, Math.min(MAX_PARTICLE_POOL, eff.particle_count));

    const padBottom = Math.max(12, Math.round(this.height * 0.08));
    const maxBarHeight = Math.max(24, this.height - padBottom - Math.max(18, this.height * 0.14));

    let energySum = 0;

    for (let i = 0; i < barCount; i++) {
      const target = this.targetBars[i];
      const current = this.displayBars[i];
      if (target >= current) {
        this.displayBars[i] = current + (target - current) * Math.min(1, dt * 26);
      } else {
        this.displayBars[i] = Math.max(target, current - decayRate * dt);
      }

      const disp = this.displayBars[i];
      energySum += disp;

      // Peak cap physics (smooth hold + fall)
      if (disp >= this.peakCaps[i]) {
        this.peakCaps[i] = disp;
        this.peakHold[i] = 0.22;
      } else if (this.peakHold[i] > 0) {
        this.peakHold[i] -= dt;
      } else {
        this.peakCaps[i] = Math.max(disp, this.peakCaps[i] - peakGravity * dt);
      }

      // Emit particles from bar tops on rising energy or high peaks
      const delta = disp - this.lastEnergy[i];
      this.lastEnergy[i] = disp;

      if (maxParticles > 0 && this.activeParticleCount < maxParticles) {
        if ((delta > 0.025 && disp > 0.14) || (disp > 0.42 && Math.random() < disp * dt * 5.2)) {
          const spawnCount = delta > 0.09 ? 2 : 1;
          for (let s = 0; s < spawnCount; s++) {
            if (this.activeParticleCount >= maxParticles) break;
            this.spawnParticle(
              (i + 0.2 + Math.random() * 0.6) / barCount,
              disp * maxBarHeight + 4,
              i / Math.max(1, barCount - 1),
              disp
            );
          }
        }
      }
    }

    // Gentle ambient drift emission when music is playing softly
    if (maxParticles > 0 && energySum > barCount * 0.06 && this.activeParticleCount < maxParticles) {
      this.spawnAccumulator += dt * Math.min(28, maxParticles * 0.16);
      while (this.spawnAccumulator >= 1 && this.activeParticleCount < maxParticles) {
        this.spawnAccumulator -= 1;
        const bi = Math.floor(Math.random() * barCount);
        const h = this.displayBars[bi];
        if (h > 0.08) {
          this.spawnParticle(
            (bi + 0.15 + Math.random() * 0.7) / barCount,
            h * maxBarHeight + 2,
            bi / Math.max(1, barCount - 1),
            h
          );
        }
      }
    }

    // Advance particles
    const speedScale = eff.particle_speed;
    let alive = 0;
    for (let i = 0; i < MAX_PARTICLE_POOL; i++) {
      const p = this.particles[i];
      if (!p.active) continue;
      p.life += dt;
      if (p.life >= p.maxLife) {
        p.active = false;
        continue;
      }
      // Subtle upward deceleration + gentle horizontal breeze
      p.vy *= Math.max(0.2, 1 - dt * 0.42);
      p.vx += Math.sin(p.life * 4.5 + p.freqRatio * 12) * 14 * dt * speedScale;
      p.y += p.vy * dt;
      p.x += (p.vx * dt) / Math.max(1, this.width);
      alive++;
    }
    this.activeParticleCount = alive;
  }

  private spawnParticle(normX: number, startY: number, freqRatio: number, energy: number): void {
    const eff = this.config.effects;
    for (let i = 0; i < MAX_PARTICLE_POOL; i++) {
      const p = this.particles[i];
      if (p.active) continue;
      p.active = true;
      p.x = normX;
      p.y = startY + Math.random() * 5;
      const spread = (Math.random() - 0.5) * 38;
      p.vx = spread * eff.particle_speed;
      p.vy = (28 + energy * 68 + Math.random() * 34) * eff.particle_speed;
      p.life = 0;
      p.maxLife = eff.particle_lifetime * (0.65 + Math.random() * 0.55);
      p.size = 1.5 + Math.random() * (1.8 + energy * 1.9);
      p.freqRatio = freqRatio;
      this.activeParticleCount++;
      return;
    }
  }

  private render(): void {
    const ctx = this.ctx;
    const w = this.width;
    const h = this.height;
    const colors = this.config.colors;
    const eff = this.config.effects;
    const win = this.config.window;

    ctx.save();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    // 1. Background (Solid with opacity OR fully transparent floating mode)
    if (colors.background_mode === "solid") {
      const bgAlpha = Math.max(0.05, Math.min(1, colors.background_opacity));
      ctx.fillStyle = rgbaString(this.cBg, bgAlpha);
      this.roundRectPath(ctx, 0, 0, w, h, 14);
      ctx.fill();

      // Subtle atmospheric bottom horizon wash matching bar primary color
      const wash = ctx.createLinearGradient(0, h, 0, h * 0.35);
      wash.addColorStop(0, rgbaString(this.cBarPrimary, 0.08 * bgAlpha));
      wash.addColorStop(1, rgbaString(this.cBarPrimary, 0));
      ctx.fillStyle = wash;
      this.roundRectPath(ctx, 0, 0, w, h, 14);
      ctx.fill();

      // Crisp hairline frame
      ctx.strokeStyle = "rgba(255, 255, 255, 0.09)";
      ctx.lineWidth = 1;
      this.roundRectPath(ctx, 0.5, 0.5, w - 1, h - 1, 13.5);
      ctx.stroke();
    }

    // 2. Apply mirror & 180-degree transforms ONLY to spectrum + particles (keep clock legible!)
    ctx.save();
    const flipX = (win.mirror_x ? -1 : 1) * (win.rotate_180 ? -1 : 1);
    const flipY = (win.mirror_y ? -1 : 1) * (win.rotate_180 ? -1 : 1);
    if (flipX !== 1 || flipY !== 1) {
      ctx.translate(w * 0.5, h * 0.5);
      ctx.scale(flipX, flipY);
      ctx.translate(-w * 0.5, -h * 0.5);
    }

    const padX = Math.max(12, Math.round(w * 0.025));
    const padBottom = Math.max(12, Math.round(h * 0.08));
    const baseY = h - padBottom;
    const drawW = Math.max(20, w - padX * 2);
    const maxBarHeight = Math.max(24, h - padBottom - Math.max(18, h * 0.14));

    // Faint baseline rule
    if (colors.background_mode === "solid") {
      ctx.fillStyle = "rgba(255, 255, 255, 0.06)";
      ctx.fillRect(padX, baseY + 3, drawW, 1);
    }

    const barCount = Math.max(16, Math.min(128, eff.bar_count));
    const slotW = drawW / barCount;
    const barW = Math.max(1.5, slotW * eff.bar_width_ratio);
    const barOffset = (slotW - barW) * 0.5;
    const glowAmt = eff.glow_intensity;

    // 3. Draw spectrum bars
    if (glowAmt > 0.02) {
      ctx.shadowBlur = Math.round(18 * glowAmt);
    } else {
      ctx.shadowBlur = 0;
    }

    for (let i = 0; i < barCount; i++) {
      const val = this.displayBars[i];
      const peakVal = this.peakCaps[i];
      const t = i / Math.max(1, barCount - 1);
      const x = padX + i * slotW + barOffset;
      const barH = Math.max(2, val * maxBarHeight);
      const y = baseY - barH;

      const baseColor = colors.bar_use_gradient
        ? lerpRgb(this.cBarPrimary, this.cBarSecondary, t)
        : this.cBarPrimary;

      if (glowAmt > 0.02 && val > 0.05) {
        ctx.shadowColor = rgbaString(baseColor, 0.65 * glowAmt);
      } else {
        ctx.shadowColor = "transparent";
      }

      if (eff.bar_style === "segmented") {
        const segH = Math.max(3, Math.min(6, Math.round(h / 40)));
        const segGap = 2;
        const step = segH + segGap;
        const totalSegs = Math.max(1, Math.floor(barH / step));
        for (let s = 0; s < totalSegs; s++) {
          const sy = baseY - (s + 1) * step + segGap;
          const frac = s / Math.max(1, Math.floor(maxBarHeight / step));
          const segRgb = lerpRgb(baseColor, this.cBarPeak, frac * frac * 0.65);
          ctx.fillStyle = rgbaString(segRgb, 0.72 + frac * 0.28);
          this.roundRectPath(ctx, x, sy, barW, segH, Math.min(2, barW * 0.25));
          ctx.fill();
        }
      } else {
        const grad = ctx.createLinearGradient(x, baseY, x, y);
        grad.addColorStop(0, rgbaString(baseColor, 0.52));
        grad.addColorStop(0.68, rgbaString(baseColor, 0.94));
        grad.addColorStop(1, rgbaString(lerpRgb(baseColor, this.cBarPeak, 0.55), 1.0));
        ctx.fillStyle = grad;

        const radius =
          eff.bar_style === "pill"
            ? Math.min(barW * 0.5, barH * 0.5)
            : Math.min(3.5, barW * 0.35, barH * 0.5);
        this.roundRectPath(ctx, x, y, barW, barH, radius);
        ctx.fill();
      }

      // Peak highlight cap floating above bar
      if (peakVal > 0.03) {
        const capH = Math.max(2, Math.min(3.5, barW * 0.32));
        const capY = baseY - peakVal * maxBarHeight - capH - 3;
        ctx.shadowColor = glowAmt > 0.02 ? rgbaString(this.cBarPeak, 0.8 * glowAmt) : "transparent";
        ctx.fillStyle = rgbaString(this.cBarPeak, 0.92);
        this.roundRectPath(ctx, x, capY, barW, capH, capH * 0.5);
        ctx.fill();
      }
    }

    // 4. Draw rising particles
    ctx.shadowBlur = glowAmt > 0.02 ? Math.round(14 * glowAmt) : 0;
    for (let i = 0; i < MAX_PARTICLE_POOL; i++) {
      const p = this.particles[i];
      if (!p.active) continue;
      const lifeRatio = p.life / p.maxLife;
      const alpha = Math.pow(1 - lifeRatio, 1.35) * 0.95;
      if (alpha <= 0.02) continue;

      const px = padX + p.x * drawW;
      const py = baseY - p.y;
      if (py < -12 || py > h + 12) continue;

      let pRgb: RgbColor;
      if (colors.particle_color_mode === "solid") {
        pRgb = this.cParticleSolid;
      } else {
        const axis = colors.particle_gradient_axis === "spectrum" ? p.freqRatio : lifeRatio;
        pRgb = lerpRgb(this.cParticleStart, this.cParticleEnd, axis);
      }

      const r = p.size * (0.55 + 0.45 * (1 - lifeRatio));
      ctx.fillStyle = rgbaString(pRgb, alpha);
      ctx.shadowColor = glowAmt > 0.02 ? rgbaString(pRgb, alpha * 0.85 * glowAmt) : "transparent";
      ctx.beginPath();
      ctx.arc(px, py, r, 0, Math.PI * 2);
      ctx.fill();
    }

    ctx.restore(); // end mirror transform

    // 5. Optional Clock Overlay (always upright and legible)
    if (this.config.clock.enabled) {
      this.drawClock(ctx, w, h);
    }

    ctx.restore();
  }

  private drawClock(ctx: CanvasRenderingContext2D, w: number, h: number): void {
    const clk = this.config.clock;
    const now = new Date();
    const hh = String(now.getHours()).padStart(2, "0");
    const mm = String(now.getMinutes()).padStart(2, "0");
    const ss = String(now.getSeconds()).padStart(2, "0");
    const timeText = clk.show_seconds ? `${hh}:${mm}:${ss}` : `${hh}:${mm}`;

    const month = String(now.getMonth() + 1).padStart(2, "0");
    const day = String(now.getDate()).padStart(2, "0");
    const weekdays = ["日", "一", "二", "三", "四", "五", "六"];
    const dateText = `${month}/${day} 周${weekdays[now.getDay()]}`;

    const baseSize = Math.max(16, Math.min(54, h * 0.16)) * clk.scale;
    const dateSize = Math.max(10, baseSize * 0.36);

    ctx.save();
    ctx.font = `600 ${Math.round(baseSize)}px "SF Mono", "JetBrains Mono", "Cascadia Mono", ui-monospace, monospace`;
    ctx.fillStyle = rgbaString(this.cClock, clk.opacity);
    ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
    ctx.shadowBlur = 10;
    ctx.shadowOffsetY = 1;

    const padX = Math.max(18, Math.round(w * 0.03));
    const padY = Math.max(16, Math.round(h * 0.08));

    let x = w - padX;
    let y = padY;
    ctx.textBaseline = "top";

    switch (clk.position) {
      case "top_left":
        ctx.textAlign = "left";
        x = padX;
        y = padY;
        break;
      case "top_center":
        ctx.textAlign = "center";
        x = w * 0.5;
        y = padY;
        break;
      case "center":
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        x = w * 0.5;
        y = clk.show_date ? h * 0.44 : h * 0.48;
        break;
      case "top_right":
      default:
        ctx.textAlign = "right";
        x = w - padX;
        y = padY;
        break;
    }

    ctx.fillText(timeText, x, y);

    if (clk.show_date) {
      ctx.font = `500 ${Math.round(dateSize)}px "SF Pro Text", "PingFang SC", "Microsoft YaHei UI", sans-serif`;
      ctx.fillStyle = rgbaString(this.cClock, clk.opacity * 0.72);
      const dateY =
        clk.position === "center"
          ? y + baseSize * 0.68
          : y + baseSize * 1.08;
      ctx.fillText(dateText, x, dateY);
    }

    ctx.restore();
  }

  private roundRectPath(
    ctx: CanvasRenderingContext2D,
    x: number,
    y: number,
    w: number,
    h: number,
    r: number
  ): void {
    const cr = Math.max(0, Math.min(r, w * 0.5, h * 0.5));
    ctx.beginPath();
    ctx.moveTo(x + cr, y);
    ctx.lineTo(x + w - cr, y);
    ctx.quadraticCurveTo(x + w, y, x + w, y + cr);
    ctx.lineTo(x + w, y + h - cr);
    ctx.quadraticCurveTo(x + w, y + h, x + w - cr, y + h);
    ctx.lineTo(x + cr, y + h);
    ctx.quadraticCurveTo(x, y + h, x, y + h - cr);
    ctx.lineTo(x, y + cr);
    ctx.quadraticCurveTo(x, y, x + cr, y);
    ctx.closePath();
  }
}
