/**
 * PHOTO SORTER V3 — VideoOverlay
 * Plays the current item in a <video> element layered over the canvas when
 * the item is a video. The canvas underneath still shows the extracted
 * poster frame, so the filmstrip and caching work unchanged and there is
 * always something to look at if the codec can't be played.
 */

import { convertFileSrc } from '@tauri-apps/api/core';

export const VIDEO_EXTENSIONS = ['MP4', 'MOV', 'M4V', 'HEVC'];
export const HEIF_EXTENSIONS = ['HEIC', 'HEIF'];

/** Shown when WebView2 can't decode the clip (almost always HEVC/H.265
 * from an iPhone without Microsoft's codec installed). */
export const HEVC_CODEC_MISSING_TEXT = 'Pasang HEVC Video Extensions dari Microsoft Store';

// Raw HEVC elementary streams have no container: browsers can't play them,
// so only the poster frame is shown.
const POSTER_ONLY_EXTENSIONS = ['HEVC'];

const VOLUME_KEY = 'video-volume';
const MUTED_KEY = 'video-muted';

export function extOf(path: string): string {
  const name = path.split(/[\\/]/).pop() || '';
  const dot = name.lastIndexOf('.');
  return dot >= 0 ? name.slice(dot + 1).toUpperCase() : '';
}

export function isVideoPath(path: string): boolean {
  return VIDEO_EXTENSIONS.includes(extOf(path));
}

export function isHeifPath(path: string): boolean {
  return HEIF_EXTENSIONS.includes(extOf(path));
}

export function isPlayablePath(path: string): boolean {
  return isVideoPath(path) && !POSTER_ONLY_EXTENSIONS.includes(extOf(path));
}

/** "m:ss" or "h:mm:ss" for the filmstrip badge; '' when unknown. */
export function formatDuration(secs: number | null | undefined): string {
  if (secs == null || !Number.isFinite(secs) || secs <= 0) return '';
  const total = Math.round(secs);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** Saved volume (0..1) and mute state; defaults: full volume, not muted. */
export function loadVolume(store: Pick<Storage, 'getItem'>): { volume: number; muted: boolean } {
  const v = parseFloat(store.getItem(VOLUME_KEY) ?? '');
  return {
    volume: Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 1,
    muted: store.getItem(MUTED_KEY) === '1',
  };
}

export function saveVolume(store: Pick<Storage, 'setItem'>, volume: number, muted: boolean) {
  store.setItem(VOLUME_KEY, String(volume));
  store.setItem(MUTED_KEY, muted ? '1' : '0');
}

export class VideoOverlay {
  private el: HTMLVideoElement;
  private badge: HTMLElement | null;
  private currentPath: string | null = null;
  // Set while the app itself changes volume/mute (autoplay fallback), so
  // only the user's own choices are remembered.
  private programmaticVolume = false;

  constructor(videoId: string, badgeId: string, private onUnplayable: (path: string, message: string) => void) {
    this.el = document.getElementById(videoId) as HTMLVideoElement;
    this.badge = document.getElementById(badgeId);
    const saved = loadVolume(localStorage);
    this.el.volume = saved.volume;
    this.el.muted = saved.muted;
    this.el.loop = true;
    this.el.addEventListener('volumechange', () => {
      if (!this.programmaticVolume) saveVolume(localStorage, this.el.volume, this.el.muted);
    });
    // Never keep keyboard focus: Space/arrows/1-2-3 belong to the culling hotkeys.
    this.el.addEventListener('focus', () => this.el.blur());
    this.el.addEventListener('error', () => this.fail());
    // Audio-only playback of an HEVC clip (no video decoder) shows up as a
    // 0x0 video once data is loaded.
    this.el.addEventListener('loadeddata', () => {
      if (this.el.videoWidth === 0 && this.el.videoHeight === 0) this.fail();
    });
  }

  /** Show `path` if it is a video, otherwise hide the player. */
  update(path: string | null) {
    if (!path || !isVideoPath(path)) {
      this.hide();
      return;
    }
    if (this.currentPath === path) return;
    this.hidePlayer();
    this.currentPath = path;
    if (!isPlayablePath(path)) {
      this.setBadge(true);
      return;
    }
    this.setBadge(false);
    this.el.src = convertFileSrc(path);
    this.el.style.display = 'block';
    this.el.play().catch(() => {
      // Autoplay with sound may be refused; retry muted (the user unmutes).
      if (!this.el.muted && this.currentPath === path) {
        this.programmaticVolume = true;
        this.el.muted = true;
        // volumechange is dispatched asynchronously: clear the flag after it.
        setTimeout(() => { this.programmaticVolume = false; }, 0);
        this.el.play().catch(() => { /* stays paused until the user presses play */ });
      }
    });
  }

  hide() {
    this.hidePlayer();
    this.setBadge(false);
    this.currentPath = null;
  }

  /**
   * Hide the player and wait until the webview has let go of the file
   * (Windows can't move or trash a file that is still open).
   */
  release(): Promise<void> {
    const hadSource = !!this.el.getAttribute('src');
    this.hide();
    if (!hadSource) return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, 300));
  }

  isActive(): boolean {
    return this.el.style.display === 'block';
  }

  togglePlay() {
    if (!this.isActive()) return;
    if (this.el.paused) this.el.play().catch(() => {});
    else this.el.pause();
  }

  toggleMute() {
    if (!this.isActive()) return;
    this.el.muted = !this.el.muted;
  }

  seekBy(seconds: number) {
    if (!this.isActive() || !Number.isFinite(this.el.duration)) return;
    this.el.currentTime = Math.max(0, Math.min(this.el.duration, this.el.currentTime + seconds));
  }

  private fail() {
    if (!this.currentPath || !this.el.getAttribute('src')) return;
    const failed = this.currentPath;
    this.hidePlayer();
    this.setBadge(true);
    this.onUnplayable(failed, HEVC_CODEC_MISSING_TEXT);
  }

  private hidePlayer() {
    this.el.pause();
    if (this.el.getAttribute('src')) {
      this.el.removeAttribute('src');
      this.el.load(); // release the file handle (Windows can't move open files)
    }
    this.el.style.display = 'none';
  }

  private setBadge(visible: boolean) {
    if (this.badge) this.badge.style.display = visible ? 'block' : 'none';
  }
}

/**
 * Animated GIFs: the canvas can only paint a static frame, so the GIF plays
 * in an <img> on top while the view is untouched. Any zoom, pan or rotate
 * hides it and the canvas (first frame) takes over.
 */
export class GifOverlay {
  private el: HTMLImageElement;
  private currentPath: string | null = null;

  constructor(imgId: string) {
    this.el = document.getElementById(imgId) as HTMLImageElement;
  }

  update(path: string | null, rotation: number) {
    if (!path || extOf(path) !== 'GIF' || rotation !== 0) {
      this.hide();
      return;
    }
    if (this.currentPath === path && this.el.complete && this.el.naturalWidth > 0) {
      this.el.style.display = 'block';
      return;
    }
    this.currentPath = path;
    // Only cover the canvas once the animation has loaded (no blank flash;
    // if it fails to load, the canvas keeps showing the first frame).
    this.el.onload = () => { if (this.currentPath === path) this.el.style.display = 'block'; };
    this.el.onerror = () => { if (this.currentPath === path) this.hide(); };
    this.el.src = convertFileSrc(path);
  }

  hide() {
    this.el.style.display = 'none';
    this.el.onload = null;
    this.el.onerror = null;
    if (this.currentPath) {
      this.el.removeAttribute('src');
      this.currentPath = null;
    }
  }
}
