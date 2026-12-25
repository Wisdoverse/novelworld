import type { PropsWithChildren } from 'react';
import { renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MAX_CHAPTER_TRANSLATION_BYTES,
  chapterTranslationByteLength,
  isChapterTranslationSupported,
  isPredominantlyChinese,
  chapterTranslationRetryDelay,
  shouldRetryChapterTranslation,
  useChapterTranslation,
} from './useChapterTranslation';

const api = vi.hoisted(() => ({ post: vi.fn() }));

vi.mock('@/shared/api/client', () => ({ apiClient: api }));

const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });

function wrapper({ children }: PropsWithChildren) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;
}

function httpError(status: number, retryAfter?: string) {
  return {
    isAxiosError: true,
    response: {
      status,
      headers: retryAfter === undefined ? {} : { 'retry-after': retryAfter },
    },
  };
}

describe('chapter translation query', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    queryClient.clear();
  });

  it('calls the authenticated novel translation endpoint only when requested', async () => {
    api.post.mockResolvedValue({ data: { content: '第二章' } });
    const { result, rerender } = renderHook(
      ({ enabled }) => useChapterTranslation('novel', 2, 'Chapter two', enabled),
      { initialProps: { enabled: false }, wrapper },
    );

    expect(api.post).not.toHaveBeenCalled();
    rerender({ enabled: true });

    await waitFor(() => expect(result.current.data?.content).toBe('第二章'));
    expect(api.post).toHaveBeenCalledWith(
      '/novels/novel/chapters/2/translation',
      { content: 'Chapter two' },
      { timeout: 190_000 },
    );
  });

  it('accepts exactly 48,000 UTF-8 bytes and blocks 48,001 bytes before a request', () => {
    const atLimit = 'a'.repeat(MAX_CHAPTER_TRANSLATION_BYTES);
    const overLimit = `${atLimit}a`;

    expect(chapterTranslationByteLength(atLimit)).toBe(48_000);
    expect(isChapterTranslationSupported(atLimit)).toBe(true);
    expect(chapterTranslationByteLength(overLimit)).toBe(48_001);
    expect(isChapterTranslationSupported(overLimit)).toBe(false);

    renderHook(
      () => useChapterTranslation('novel', 2, overLimit, true),
      { wrapper },
    );
    expect(api.post).not.toHaveBeenCalled();
  });

  it('measures the UTF-8 payload rather than JavaScript code units', () => {
    expect(chapterTranslationByteLength('中')).toBe(3);
  });

  it('skips Chinese prose but keeps English and Japanese eligible for translation', () => {
    expect(isPredominantlyChinese('第一章：欢迎来到魔法世界。Harry 抬起头。')).toBe(true);
    expect(isPredominantlyChinese('第一章：繁體中文也不需要翻譯。')).toBe(true);
    expect(isPredominantlyChinese('Harry opened the door. 第一章')).toBe(false);
    expect(isPredominantlyChinese('彼は学校に行きました。')).toBe(false);
  });

  it('counts alphabetic Roman numerals at the two-thirds Han boundary', () => {
    for (let han = 0; han <= 8; han += 1) {
      for (let roman = 0; roman <= 4; roman += 1) {
        const expected = han > 0 && han >= 2 * roman;
        const source = '中'.repeat(han) + 'Ⅰ'.repeat(roman);
        const separated = '中 1。'.repeat(han) + 'Ⅰ 1。'.repeat(roman);

        expect(isPredominantlyChinese(source), `Han=${han}, Roman=${roman}`).toBe(expected);
        expect(isPredominantlyChinese(separated), `Han=${han}, Roman=${roman} with separators`).toBe(expected);
      }
    }
  });

  it.each([409, 429])('keeps retrying HTTP %i responses within the busy budget', (status) => {
    const error = httpError(status, '5');

    expect(shouldRetryChapterTranslation(54, error)).toBe(true);
    expect(shouldRetryChapterTranslation(55, error)).toBe(false);
  });

  it('limits ordinary errors to three exponential-backoff retries', () => {
    const error = httpError(500);

    expect(shouldRetryChapterTranslation(2, error)).toBe(true);
    expect(shouldRetryChapterTranslation(3, error)).toBe(false);
    expect(chapterTranslationRetryDelay(0, error)).toBe(1_000);
    expect(chapterTranslationRetryDelay(1, error)).toBe(2_000);
    expect(chapterTranslationRetryDelay(2, error)).toBe(4_000);
  });

  it('does not retry the backend payload-contract rejection', () => {
    expect(shouldRetryChapterTranslation(0, httpError(422))).toBe(false);
  });

  it('honors Retry-After for busy responses and clamps it to one through five seconds', () => {
    expect(chapterTranslationRetryDelay(0, httpError(409, '3'))).toBe(3_000);
    expect(chapterTranslationRetryDelay(0, httpError(429, '0'))).toBe(1_000);
    expect(chapterTranslationRetryDelay(0, httpError(429, '12'))).toBe(5_000);
    expect(chapterTranslationRetryDelay(0, httpError(409))).toBe(5_000);
  });
});
