import { describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (p: string) => p }));

import { extOf, isPlayablePath, isVideoPath } from './video';

describe('video path helpers', () => {
  it('extracts upper-case extensions from Windows and POSIX paths', () => {
    expect(extOf('C:/Users/me/DCIM/clip.Mp4')).toBe('MP4');
    expect(extOf('C:\\Users\\me\\a.b\\IMG_1.HEIC')).toBe('HEIC');
    expect(extOf('/no/extension')).toBe('');
  });

  it('recognises video files', () => {
    for (const p of ['a.mp4', 'b.MOV', 'c.m4v', 'd.hevc']) expect(isVideoPath(p)).toBe(true);
    for (const p of ['a.jpg', 'b.gif', 'c.heic', 'd.png']) expect(isVideoPath(p)).toBe(false);
  });

  it('treats raw .hevc streams as poster-only', () => {
    expect(isPlayablePath('clip.mov')).toBe(true);
    expect(isPlayablePath('clip.hevc')).toBe(false);
    expect(isPlayablePath('photo.jpg')).toBe(false);
  });
});
