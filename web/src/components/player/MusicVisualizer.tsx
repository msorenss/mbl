import { type Accessor, createEffect, onCleanup } from "solid-js";
import { BeatDetector, bandLevels, easeLevels, type VisualizerStyle } from "../../utils/visualizer";

type Particle = { angle: number; radius: number; speed: number; life: number };

/** Behind the audio view: a picture drawn from the music the player is playing. */
export function MusicVisualizer(props: {
  style: Accessor<VisualizerStyle>;
  analyser: Accessor<AnalyserNode | null>;
}) {
  let canvas: HTMLCanvasElement | undefined;
  let frame = 0;
  let levels: number[] = [];
  let glow = 0;
  let particles: Particle[] = [];
  const beats = new BeatDetector();
  const calm =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let lastDraw = 0;

  const accent = () =>
    (canvas && getComputedStyle(canvas).getPropertyValue("--accent").trim()) || "#f5a524";

  const draw = (now: number) => {
    frame = requestAnimationFrame(draw);
    // With reduced motion: four calm pictures a second instead of sixty.
    if (calm && now - lastDraw < 250) return;
    lastDraw = now;
    const analyser = props.analyser();
    const style = props.style();
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx || !analyser || style === "off") return;

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.round(canvas.clientWidth * dpr);
    const h = Math.round(canvas.clientHeight * dpr);
    if (!w || !h) return;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }

    const color = accent();
    const sampleRate = analyser.context.sampleRate;
    const bins = new Uint8Array(analyser.frequencyBinCount);
    analyser.getByteFrequencyData(bins);
    const count = style === "bars" ? 48 : 64;
    levels = easeLevels(
      levels.length === count ? levels : [],
      bandLevels(bins, count, sampleRate),
      calm ? 1 : 0.6,
      calm ? 1 : 0.12,
    );
    const bass = (levels[0] + levels[1] + levels[2] + levels[3]) / 4;
    const beat = beats.feed(bass, now);
    glow = Math.max(glow * 0.9, beat && !calm ? 1 : bass * 0.6);

    ctx.clearRect(0, 0, w, h);
    // A soft light behind everything that swells with the bass.
    const halo = ctx.createRadialGradient(w / 2, h / 2, 0, w / 2, h / 2, Math.max(w, h) * 0.6);
    halo.addColorStop(0, withAlpha(color, 0.18 + glow * 0.22));
    halo.addColorStop(1, "transparent");
    ctx.fillStyle = halo;
    ctx.fillRect(0, 0, w, h);

    if (style === "rings") drawRings(ctx, w, h, dpr, color, beat);
    else if (style === "bars") drawBars(ctx, w, h, dpr, color);
    else drawWave(ctx, analyser, w, h, dpr, color);
  };

  const drawRings = (
    ctx: CanvasRenderingContext2D,
    w: number,
    h: number,
    dpr: number,
    color: string,
    beat: boolean,
  ) => {
    const cx = w / 2;
    const cy = h / 2;
    const base = Math.min(w, h) * 0.2 * (1 + glow * 0.08);
    const reach = Math.min(w, h) * 0.14;
    // The spectrum as a ring, mirrored so it closes without a seam.
    ctx.beginPath();
    const n = levels.length;
    for (let i = 0; i <= n * 2; i++) {
      const level = levels[i < n ? i : Math.max(0, 2 * n - 1 - i)] ?? 0;
      const angle = (i / (n * 2)) * Math.PI * 2 - Math.PI / 2;
      const r = base + level * reach;
      const x = cx + Math.cos(angle) * r;
      const y = cy + Math.sin(angle) * r;
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.closePath();
    ctx.lineWidth = 2 * dpr;
    ctx.strokeStyle = color;
    ctx.fillStyle = withAlpha(color, 0.08 + glow * 0.1);
    ctx.fill();
    ctx.stroke();
    // A thin inner ring that pulses on beats.
    ctx.beginPath();
    ctx.arc(cx, cy, base * (0.82 + glow * 0.1), 0, Math.PI * 2);
    ctx.lineWidth = 1 * dpr;
    ctx.strokeStyle = withAlpha(color, 0.35 + glow * 0.5);
    ctx.stroke();
    // Sparks thrown outwards on beats.
    if (beat && !calm && particles.length < 160) {
      for (let i = 0; i < 18; i++)
        particles.push({
          angle: Math.random() * Math.PI * 2,
          radius: base,
          speed: (1.5 + Math.random() * 3) * dpr,
          life: 1,
        });
    }
    particles = particles.filter((p) => p.life > 0);
    for (const p of particles) {
      p.radius += p.speed;
      p.life -= 0.02;
      ctx.beginPath();
      ctx.arc(
        cx + Math.cos(p.angle) * p.radius,
        cy + Math.sin(p.angle) * p.radius,
        2 * dpr,
        0,
        Math.PI * 2,
      );
      ctx.fillStyle = withAlpha(color, Math.max(0, p.life));
      ctx.fill();
    }
  };

  const drawBars = (
    ctx: CanvasRenderingContext2D,
    w: number,
    h: number,
    dpr: number,
    color: string,
  ) => {
    // Bass in the middle, treble outwards on both sides, standing on the bottom edge.
    const n = levels.length;
    const gap = 2 * dpr;
    const barW = Math.max(dpr, (w - gap * (n * 2 - 1)) / (n * 2));
    const maxH = h * 0.42;
    ctx.fillStyle = color;
    for (let i = 0; i < n; i++) {
      const barH = Math.max(2 * dpr, levels[i] * maxH);
      const offset = i * (barW + gap);
      const y = h - barH;
      ctx.globalAlpha = 0.45 + levels[i] * 0.55;
      roundTop(ctx, w / 2 + offset + gap / 2, y, barW, barH, 4 * dpr);
      roundTop(ctx, w / 2 - offset - gap / 2 - barW, y, barW, barH, 4 * dpr);
    }
    ctx.globalAlpha = 1;
  };

  const drawWave = (
    ctx: CanvasRenderingContext2D,
    analyser: AnalyserNode,
    w: number,
    h: number,
    dpr: number,
    color: string,
  ) => {
    const samples = new Uint8Array(analyser.fftSize);
    analyser.getByteTimeDomainData(samples);
    const amp = h * 0.2 * (1 + glow * 0.3);
    ctx.lineWidth = 2 * dpr;
    ctx.lineJoin = "round";
    for (const [shift, alpha] of [
      [0, 1],
      [6 * dpr, 0.35],
    ] as const) {
      ctx.beginPath();
      for (let i = 0; i < samples.length; i++) {
        const x = (i / (samples.length - 1)) * w;
        const y = h * 0.66 + shift + ((samples[i] - 128) / 128) * amp;
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.strokeStyle = withAlpha(color, alpha);
      ctx.stroke();
    }
  };

  createEffect(() => {
    const on = props.style() !== "off" && props.analyser() !== null;
    cancelAnimationFrame(frame);
    if (on) frame = requestAnimationFrame(draw);
    else canvas?.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
  });
  onCleanup(() => cancelAnimationFrame(frame));

  return (
    <div aria-hidden="true" style={{ position: "absolute", inset: 0, "pointer-events": "none" }}>
      <canvas
        ref={canvas}
        data-testid="music-visualizer"
        style={{ display: "block", width: "100%", height: "100%" }}
      />
    </div>
  );
}

function roundTop(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  const radius = Math.min(r, w / 2, h);
  ctx.beginPath();
  ctx.moveTo(x, y + h);
  ctx.lineTo(x, y + radius);
  ctx.quadraticCurveTo(x, y, x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + radius);
  ctx.lineTo(x + w, y + h);
  ctx.closePath();
  ctx.fill();
}

/** A CSS colour (hex, rgb() or a name) with the given opacity. */
export function withAlpha(color: string, alpha: number): string {
  const a = Math.max(0, Math.min(1, alpha));
  const hex = color.match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
  if (hex) {
    const v = hex[1].length === 3 ? [...hex[1]].map((c) => c + c).join("") : hex[1];
    const n = Number.parseInt(v, 16);
    return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${a})`;
  }
  return `color-mix(in srgb, ${color} ${Math.round(a * 100)}%, transparent)`;
}
