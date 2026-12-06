/**
 * PHOTO SORTER V3 — VideoOverlay
 * Plays the current item in a <video> element layered over the canvas when
 * the item is a video. The canvas underneath still shows the extracted
 * poster frame, so compare mode, the filmstrip and caching work unchanged
 * and there is always something to look at if the codec can't be played.
 */

import { convertFileSrc } from '@tauri-apps/api/core';

export const VIDEO_EXTENSIONS = ['MP4', 'MOV', 'M4V', 'HEVC'];
export const HEIF_EXTENSIONS = ['HEIC', 'HEIF'];

// Raw HEVC elementary streams have no container: browsers can't play them,
// so only the poster frame is shown.
const POSTER_ONLY_EXTENSIONS = ['HEVC'];

export function extOf(path: string): string {
  const name = path.split(/[\\/]/).pop() || '';
  const dot = name.lastIndexOf('.');
  return dot >= 0 ? name.slice(dot + 1).toUpperCase() : '';
}

export function isVideoPath(path: string): boolean {
  return VIDEO_EXTENSIONS.includes(extOf(path));
}

export function isPlayablePath(path: string): boolean {
  return isVideoPath(path) && !POSTER_ONLY_EXTENSIONS.includes(extOf(path));
}

export class VideoOverlay {
  private el: HTMLVideoElement;
  private badge: HTMLElement | null;
  private currentPath: string | null = null;

  constructor(videoId: string, badgeId: string, private onUnplayable: (path: string) => void) {
    this.el = document.getElementById(videoId) as HTMLVideoElement;
    this.badge = document.getElementById(badgeId);
    // Muted autoplay is always allowed; the user can unmute with the native
    // controls and the choice sticks because the element is reused.
    this.el.muted = true;
    this.el.loop = true;
    // Never keep keyboard focus: Space/arrows belong to the culling hotkeys.
    this.el.addEventListener('focus', () => this.el.blur());
    this.el.addEventListener('error', () => {
      if (!this.currentPath || !this.el.getAttribute('src')) return;
      const failed = this.currentPath;
      this.hidePlayer();
      this.setBadge(true);
      this.onUnplayable(failed);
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
    this.el.play().catch(() => { /* paused until the user presses play */ });
  }

  hide() {
    this.hidePlayer();
    this.setBadge(false);
    this.currentPath = null;
  }

  isActive(): boolean {
    return this.el.style.display === 'block';
  }

  togglePlay() {
    if (!this.isActive()) return;
    if (this.el.paused) this.el.play().catch(() => {});
    else this.el.pause();
  }

  seekBy(seconds: number) {
    if (!this.isActive() || !Number.isFinite(this.el.duration)) return;
    this.el.currentTime = Math.max(0, Math.min(this.el.duration, this.el.currentTime + seconds));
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
