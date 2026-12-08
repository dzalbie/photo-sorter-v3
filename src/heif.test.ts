import { describe, expect, it } from 'vitest';
import { HEIF_CODEC_MISSING_TEXT, isHeifCodecMissing } from './heif';

describe('HEIF codec notice', () => {
  it('recognises the backend codec-missing error in its IPC shapes', () => {
    expect(isHeifCodecMissing(HEIF_CODEC_MISSING_TEXT)).toBe(true);
    expect(isHeifCodecMissing(new Error(HEIF_CODEC_MISSING_TEXT))).toBe(true);
    expect(isHeifCodecMissing('HEIC/HEIF preview needs ffmpeg 7.1+ on PATH')).toBe(true);
    expect(isHeifCodecMissing('Pasang HEVC Video Extensions dari Microsoft Store (dibutuhkan untuk foto HEIC)')).toBe(true);
  });

  it('ignores unrelated load errors', () => {
    expect(isHeifCodecMissing('Failed to load image data.')).toBe(false);
    expect(isHeifCodecMissing(undefined)).toBe(false);
  });

  it('uses the exact message the backend sends on Windows', () => {
    expect(HEIF_CODEC_MISSING_TEXT).toBe('Pasang HEIF Image Extensions dari Microsoft Store');
  });
});
