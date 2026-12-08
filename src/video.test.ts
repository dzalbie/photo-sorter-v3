import { describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (p: string) => p }));

import {
  extOf, formatDuration, HEVC_CODEC_MISSING_TEXT, isPlayablePath, isVideoPath, loadVolume, saveVolume,
} from './video';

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

describe('video duration badge', () => {
  it('formats seconds as m:ss / h:mm:ss', () => {
    expect(formatDuration(12.4)).toBe('0:12');
    expect(formatDuration(75)).toBe('1:15');
    expect(formatDuration(3725)).toBe('1:02:05');
  });

  it('hides unknown durations', () => {
    expect(formatDuration(null)).toBe('');
    expect(formatDuration(undefined)).toBe('');
    expect(formatDuration(0)).toBe('');
    expect(formatDuration(NaN)).toBe('');
  });
});

describe('volume memory', () => {
  it('round-trips volume and mute state', () => {
    const data = new Map<string, string>();
    const store = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => { data.set(k, v); } };
    expect(loadVolume(store)).toEqual({ volume: 1, muted: false });
    saveVolume(store, 0.35, true);
    expect(loadVolume(store)).toEqual({ volume: 0.35, muted: true });
  });

  it('clamps corrupt saved values', () => {
    const store = { getItem: (k: string) => (k === 'video-volume' ? '7' : null) };
    expect(loadVolume(store).volume).toBe(1);
  });
});

describe('HEVC message', () => {
  it('uses the requested Indonesian text', () => {
    expect(HEVC_CODEC_MISSING_TEXT).toBe('Pasang HEVC Video Extensions dari Microsoft Store');
  });
});
