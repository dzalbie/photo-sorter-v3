/**
 * PHOTO SORTER V3 — HEIC/HEIF codec notice
 * Windows decodes HEIC through the "HEIF Image Extensions" Store package.
 * When it is missing the backend answers previews with the message below;
 * the viewer then shows a placeholder card plus the message, and the file
 * can still be rated, picked and exported.
 */

export const HEIF_CODEC_MISSING_TEXT = 'Pasang HEIF Image Extensions dari Microsoft Store';

/** True when a HEIC/HEIF preview error means a codec is missing: the HEIF
 * extension itself, or the HEVC one that HEIC pixels need. */
export function isHeifCodecMissing(err: unknown): boolean {
  const msg = typeof err === 'string' ? err : (err as { message?: string })?.message ?? String(err);
  return msg.includes('HEIF') || msg.includes('HEVC');
}

let placeholder: Promise<HTMLImageElement> | null = null;

/** A 3:2 dark card labelled "HEIC", drawn once and reused. */
export function heifPlaceholderImage(): Promise<HTMLImageElement> {
  if (!placeholder) {
    placeholder = new Promise((resolve, reject) => {
      const c = document.createElement('canvas');
      c.width = 1200; c.height = 800;
      const ctx = c.getContext('2d')!;
      ctx.fillStyle = '#18181f';
      ctx.fillRect(0, 0, c.width, c.height);
      ctx.strokeStyle = '#3a3a4a';
      ctx.lineWidth = 10;
      ctx.strokeRect(420, 260, 360, 280);
      ctx.fillStyle = '#c8c8d6';
      ctx.font = 'bold 72px -apple-system, "Segoe UI", sans-serif';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText('HEIC', 600, 400);
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = reject;
      img.src = c.toDataURL('image/png');
    });
  }
  return placeholder;
}

export class MediaNotice {
  private el: HTMLElement | null;
  constructor(id: string) {
    this.el = document.getElementById(id);
  }
  show(text: string) {
    if (!this.el) return;
    this.el.textContent = text;
    this.el.style.display = 'block';
  }
  hide() {
    if (this.el) this.el.style.display = 'none';
  }
}
