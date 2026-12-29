import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { AxiosError, type AxiosResponse } from 'axios';
import { MemoryRouter } from 'react-router-dom';
import { toast } from 'sonner';
import { afterEach, expect, it, vi } from 'vitest';
import { apiClient } from '@/shared/api/client';
import { queryClient } from '@/shared/api/queryClient';
import { setLocale } from '@/shared/lib/i18n';
import { ShelfPage } from './ShelfPage';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));
vi.mock('@/features/auth', () => ({
  useAuthStore: (select: (state: { user: { id: string } }) => unknown) => select({ user: { id: 'reader' } }),
}));

const ids = { A: 'bd18c007-89da-4eb6-86f3-ff9b903c4178', B: '933ae37a-d505-4f70-a16b-bb8b33a32b58' };
const books = ['A', 'B'] as const;
type Book = typeof books[number];
const title = (book: Book) => `Shelf book ${book}`;
const retryPath = (book: Book) => `/novels/${ids[book]}/retry`;
const retryButton = (book: Book) => within(screen.getByText(title(book)).parentElement!)
  .queryByRole<HTMLButtonElement>('button', { name: /^(Retry parsing|Retrying…)$/ });

function deferredRetry() {
  let resolve!: (response: AxiosResponse) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<AxiosResponse>((settle, fail) => {
    resolve = settle;
    reject = fail;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  cleanup();
  queryClient.clear();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

const histories = [202, 503].flatMap(aStatus =>
  (['solo', 'sequential', 'AB', 'BA'] as const).map(order => ({ aStatus, order })),
);

it.each(histories)('keeps shelf retry A=$aStatus and $order on the right cards', async ({ aStatus, order }) => {
  setLocale('en');
  const requests = { A: deferredRetry(), B: deferredRetry() };
  let accepted: Book | undefined;
  const expectedSuccesses: [string][] = [];
  const expectedErrors: [string][] = [];
  const get = vi.spyOn(apiClient, 'get').mockImplementation(async path => {
    expect(path).toBe('/novels');
    const order = accepted === undefined ? books : [...books].reverse();
    return {
      data: order.map(book => ({
        id: ids[book],
        title: title(book),
        status: accepted === book ? 'parsing' : 'error',
        total_chapters: 0,
        updated_at: '2026-01-01T00:00:00Z',
        parse_error: accepted === book ? undefined : 'Source storage is unavailable; retry the import',
      })),
    } as AxiosResponse;
  });
  const post = vi.spyOn(apiClient, 'post').mockImplementation(path => {
    const book = books.find(candidate => path === retryPath(candidate));
    if (!book) throw new Error(`Unexpected retry path ${path}`);
    return requests[book].promise;
  });
  const click = async (book: Book) => {
    await act(async () => { fireEvent.click(retryButton(book)!); });
    await waitFor(() => expect(retryButton(book)?.disabled).toBe(true));
    expect(post).toHaveBeenLastCalledWith(retryPath(book));
  };
  const clickPending = async (pendingBooks: readonly Book[], requestCount: number) => {
    const buttons = pendingBooks.map(retryButton);
    for (const button of buttons) expect.soft(button?.disabled).toBe(true);
    await act(async () => {
      for (const button of buttons) {
        if (button?.disabled) fireEvent.click(button);
      }
    });
    expect(post).toHaveBeenCalledTimes(requestCount);
  };
  const settle = async (book: Book, remaining: number) => {
    const success = (book === 'A') === (aStatus === 202);
    const readsBefore = get.mock.calls.length;
    await act(async () => {
      if (success) {
        accepted = book;
        requests[book].resolve({
          status: 202,
          data: { novel_id: ids[book], status: 'parsing', message: 'Novel import retry started.' },
        } as AxiosResponse);
      } else {
        requests[book].reject(new AxiosError('Import capacity', 'ERR_BAD_RESPONSE', undefined, undefined, {
          status: 503,
          data: { error: { code: 'import_capacity_busy', message: 'Novel import capacity is busy; retry the request' } },
        } as AxiosResponse));
      }
    });
    await waitFor(() => {
      expect(queryClient.isMutating()).toBe(remaining);
      if (success) {
        expect(get.mock.calls.length).toBeGreaterThan(readsBefore);
        expect(screen.getAllByText(/^Shelf book [AB]$/).map(heading => heading.textContent))
          .toEqual([title('B'), title('A')]);
        expect(retryButton(book)).toBeNull();
      } else {
        expect(retryButton(book)?.textContent).toBe('Retry parsing');
        expect(retryButton(book)?.disabled).toBe(false);
      }
    });
    if (success) expectedSuccesses.push(['Parsing restarted']);
    else expectedErrors.push(['Parsing is busy. Try again later.']);
    expect.soft(vi.mocked(toast.success).mock.calls).toEqual(expectedSuccesses);
    expect.soft(vi.mocked(toast.error).mock.calls).toEqual(expectedErrors);
  };

  render(<MemoryRouter><QueryClientProvider client={queryClient}><ShelfPage /></QueryClientProvider></MemoryRouter>);
  await screen.findByText(title('A'));
  await click('A');
  await clickPending(['A'], 1);

  if (order === 'AB' || order === 'BA') {
    await click('B');
    expect(queryClient.isMutating()).toBe(2);
    for (const book of books) expect.soft(retryButton(book)?.textContent).toBe('Retrying…');
    await clickPending(books, 2);
    const [first, second] = order === 'AB' ? books : (['B', 'A'] as const);
    await settle(first, 1);
    expect.soft(retryButton(second)?.disabled).toBe(true);
    await settle(second, 0);
  } else {
    await settle('A', 0);
    if (order === 'sequential') {
      await click('B');
      await settle('B', 0);
    }
  }

  expect(post.mock.calls.map(([path]) => path)).toEqual((order === 'solo' ? ['A'] as const : books).map(retryPath));
});
