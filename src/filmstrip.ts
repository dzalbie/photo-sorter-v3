import { invoke } from '@tauri-apps/api/core';
import { invokeThumbnailData } from './ipc';
import { THUMB_ITEM_WIDTH } from './constants';
import { formatDuration, isVideoPath } from './video';
import type { ImageRecord } from './app';

// Pure virtual-scroll window math: which indices are visible for the given
// scroll position, plus a buffer of off-screen items on each side.
export function visibleRange(scrollLeft: number, viewW: number, total: number, itemWidth = THUMB_ITEM_WIDTH, buffer = 4): [number, number] {
  const startIdx = Math.max(0, Math.floor(scrollLeft / itemWidth) - buffer);
  const endIdx = Math.min(total, Math.ceil((scrollLeft + viewW) / itemWidth) + buffer);
  return [startIdx, endIdx];
}

export class FilmstripBuilder {
  private queue: Array<() => Promise<void>> = [];
  private activeWorkers = 0;
  private maxWorkers = 8;

  private allPaths: string[] = [];
  private container: HTMLElement | null = null;
  private scrollContainer: HTMLElement | null = null;
  private onNavigate: ((idx: number) => void) | null = null;
  private loadedIndices: Set<number> = new Set();
  private scrollHandler: (() => void) | null = null;

  private pushQueue(task: () => Promise<void>) {
    this.queue.push(task);
    this.processQueue();
  }

  private processQueue() {
    while (this.activeWorkers < this.maxWorkers && this.queue.length > 0) {
      const task = this.queue.shift();
      if (task) {
        this.activeWorkers++;
        task().finally(() => {
          this.activeWorkers--;
          this.processQueue();
        });
      }
    }
  }

  rebuild(imagePaths: string[], onNavigate: (idx: number) => void) {
    const container = document.getElementById('filmstrip-container');
    if (!container) return;
    container.innerHTML = '';

    this.container = container;
    this.allPaths = imagePaths;
    this.onNavigate = onNavigate;
    this.loadedIndices.clear();
    this.queue = [];

    for (let i = 0; i < imagePaths.length; i++) {
      const item = this.createThumbnailItem(i);
      container.appendChild(item);
    }

    const scrollContainer = document.getElementById('filmstrip-scroll');
    if (this.scrollHandler && this.scrollContainer) {
      this.scrollContainer.removeEventListener('scroll', this.scrollHandler);
    }
    this.scrollContainer = scrollContainer;
    this.scrollHandler = () => this.loadVisibleThumbnails();
    if (scrollContainer) {
      scrollContainer.addEventListener('scroll', this.scrollHandler);
    }

    this.loadVisibleThumbnails();
  }

  private createThumbnailItem(index: number): HTMLElement {
    const item = document.createElement('div');
    item.className = 'thumbnail-item';
    item.setAttribute('data-idx', String(index));

    const ribbon = document.createElement('div');
    ribbon.className = 'thumb-ribbon';
    item.appendChild(ribbon);

    const wrapper = document.createElement('div');
    wrapper.className = 'thumb-img-wrapper';
    const placeholder = document.createElement('div');
    placeholder.className = 'empty-text';
    placeholder.style.fontSize = '9px';
    placeholder.textContent = 'loading...';
    wrapper.appendChild(placeholder);

    const starBadge = document.createElement('span');
    starBadge.className = 'thumb-star-badge';
    starBadge.style.display = 'none';
    wrapper.appendChild(starBadge);

    if (isVideoPath(this.allPaths[index])) {
      const videoBadge = document.createElement('span');
      videoBadge.className = 'thumb-video-badge';
      videoBadge.textContent = '\u25B6';
      wrapper.appendChild(videoBadge);
    }

    const focusBar = document.createElement('div');
    focusBar.className = 'thumb-focus-bar';
    focusBar.style.display = 'none';
    const focusFill = document.createElement('div');
    focusFill.className = 'thumb-focus-fill';
    focusBar.appendChild(focusFill);
    wrapper.appendChild(focusBar);
    item.appendChild(wrapper);

    const pickBadge = document.createElement('span');
    pickBadge.className = 'thumb-pick-badge';
    pickBadge.style.display = 'none';
    pickBadge.textContent = '\u2605';
    item.appendChild(pickBadge);

    item.addEventListener('click', () => {
      if (this.onNavigate) this.onNavigate(index);
    });

    item.addEventListener('dblclick', () => {
      if (this.onNavigate) this.onNavigate(index);
    });

    return item;
  }

  private loadVisibleThumbnails() {
    if (!this.scrollContainer || !this.container) return;

    const [startIdx, endIdx] = visibleRange(
      this.scrollContainer.scrollLeft,
      this.scrollContainer.clientWidth,
      this.allPaths.length,
    );

    for (let i = startIdx; i < endIdx; i++) {
      if (this.loadedIndices.has(i)) continue;
      this.loadedIndices.add(i);

      const item = this.container.children[i] as HTMLElement;
      if (!item) continue;

      this.pushQueue(() => this.loadThumbnail(this.allPaths[i], item));
    }
  }

  private async loadThumbnail(path: string, thumbItem: HTMLElement): Promise<void> {
    try {
      const { blob, blurScore } = await invokeThumbnailData(path);
      const url = URL.createObjectURL(blob);
      const img = document.createElement('img');
      img.className = 'thumb-img';
      img.onload = () => {
        const wrapper = thumbItem.querySelector('.thumb-img-wrapper') as HTMLElement;
        if (!wrapper) return;
        const starBadge = wrapper.querySelector('.thumb-star-badge') as HTMLElement;
        const focusBar = wrapper.querySelector('.thumb-focus-bar') as HTMLElement;
        const videoBadge = wrapper.querySelector('.thumb-video-badge') as HTMLElement;
        wrapper.innerHTML = '';
        wrapper.appendChild(img);
        if (starBadge) wrapper.appendChild(starBadge);
        if (focusBar) wrapper.appendChild(focusBar);
        if (videoBadge) wrapper.appendChild(videoBadge);
        URL.revokeObjectURL(url);
      };
      img.src = url;

      if (blurScore > 0) {
        const focusFill = thumbItem.querySelector('.thumb-focus-fill') as HTMLElement;
        const focusBar = thumbItem.querySelector('.thumb-focus-bar') as HTMLElement;
        if (focusFill && focusBar) {
          const pct = Math.min(Math.floor(blurScore / 20), 100);
          focusFill.style.width = `${pct}%`;
          if (pct >= 60) focusFill.className = 'thumb-focus-fill focus-high';
          else if (pct >= 30) focusFill.className = 'thumb-focus-fill focus-medium';
          else focusFill.className = 'thumb-focus-fill focus-low';
          focusBar.style.display = 'block';
        }
      }
    } catch (err) {
      console.error('Thumbnail load failed:', err);
      const placeholder = thumbItem.querySelector('.thumb-img-wrapper .empty-text');
      if (placeholder) placeholder.textContent = 'no preview';
    }

    try {
      const meta = await invoke<ImageRecord | null>('get_image_metadata_info', { path });
      if (!meta) return;
      if (meta.media_type === 'video') {
        const badge = thumbItem.querySelector('.thumb-video-badge') as HTMLElement;
        const dur = formatDuration(meta.duration_secs);
        if (badge) badge.textContent = dur ? `\u25B6 ${dur}` : '\u25B6';
      }
      if (meta.pick === 1) {
        const badge = thumbItem.querySelector('.thumb-pick-badge') as HTMLElement;
        if (badge) badge.style.display = 'block';
        thumbItem.classList.add('thumb-picked');
      }
      if (meta.star_rating > 0) {
        const badge = thumbItem.querySelector('.thumb-star-badge') as HTMLElement;
        if (badge) {
          badge.textContent = '\u2605'.repeat(meta.star_rating);
          badge.style.display = 'block';
        }
      }
      if (meta.rating) {
        const ribbon = thumbItem.querySelector('.thumb-ribbon') as HTMLElement;
        if (ribbon) ribbon.className = `thumb-ribbon ribbon-${meta.rating.toLowerCase()}`;
      }
    } catch {
      // metadata fetch failed, ignore
    }
  }

  updateActiveItem(path: string) {
    document.querySelectorAll('.thumbnail-item').forEach(item => item.classList.remove('active'));
    const idx = this.allPaths.indexOf(path);
    if (idx < 0) return;
    const item = this.container?.children[idx] as HTMLElement;
    if (!item) return;
    item.classList.add('active');
    if (this.scrollContainer) {
      const offset = item.offsetLeft - this.scrollContainer.clientWidth / 2 + item.clientWidth / 2;
      this.scrollContainer.scrollTo({ left: offset, behavior: 'smooth' });
    }
  }

  updateRating(path: string, category: string | null) {
    if (!this.container) return;
    const idx = this.allPaths.indexOf(path);
    if (idx < 0) return;
    const item = this.container.children[idx] as HTMLElement;
    if (!item) return;
    const ribbon = item.querySelector('.thumb-ribbon') as HTMLElement;
    if (ribbon) ribbon.className = category ? `thumb-ribbon ribbon-${category.toLowerCase()}` : 'thumb-ribbon';
  }

  updateStars(path: string, count: number) {
    if (!this.container) return;
    const idx = this.allPaths.indexOf(path);
    if (idx < 0) return;
    const item = this.container.children[idx] as HTMLElement;
    if (!item) return;
    const badge = item.querySelector('.thumb-star-badge') as HTMLElement;
    if (!badge) return;
    if (count > 0) {
      badge.textContent = '\u2605'.repeat(count);
      badge.style.display = 'block';
    } else {
      badge.style.display = 'none';
    }
  }
}
