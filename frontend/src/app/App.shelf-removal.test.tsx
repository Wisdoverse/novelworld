import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { AxiosError, type AxiosResponse } from 'axios';
import { MemoryRouter, useNavigate } from 'react-router-dom';
import { toast } from 'sonner';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { useNovelCatalog } from '@/entities/novel';
import { useAuthStore } from '@/features/auth';
import { apiClient } from '@/shared/api/client';
import { queryClient } from '@/shared/api/queryClient';
import { setLocale } from '@/shared/lib/i18n';
import { worldSourceStorageKey } from '@/shared/lib/worldSourceStorage';
import { worldTurnPendingStorageKey } from '@/shared/lib/worldTurnStorage';
import { AppRoutes } from './App';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));
vi.mock('@/pages/reader', () => ({ default: () => 'Reader destination' }));

const ids = {
  A: 'bd18c007-89da-4eb6-86f3-ff9b903c4178',
  B: '933ae37a-d505-4f70-a16b-bb8b33a32b58',
  C: '0f263aad-6fa3-4f56-9d65-0402729dc7dc',
};
type Book = 'A' | 'B';
const books = ['A', 'B'] as const;
const initialAuth = useAuthStore.getState();
const adapter = apiClient.defaults.adapter;
const reader = (id: string) => ({ id, email: 'reader@example.test', role: 'user' as const });
const readers = ['reader', 'other'] as const;
const shown = (book: Book) => `Shelf book ${book}`;
const removeLabel = (book: Book) => `Remove ${shown(book)} from the shelf`;
const success = 'Removed from shelf. Add it again to continue your original world.';
const failure = 'Shelf removal failed';

beforeAll(async () => {
  await import('@/pages/shelf');
});

afterEach(() => {
  cleanup();
  queryClient.clear();
  useAuthStore.setState(initialAuth);
  sessionStorage.clear();
  apiClient.defaults.adapter = adapter;
  vi.clearAllMocks();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(settle => { resolve = settle; });
  return { promise, resolve };
}

const cases = [
  ...books.flatMap(accepted =>
    (['AB', 'BA', 'sequential', 'refetch', 'navigate', 'switch'] as const).map(order => ({ accepted, order })),
  ),
  { accepted: 'A', order: 'handoff' } as const,
];

it.each(cases)('settles a shelf removal of $accepted with $order', async ({ accepted, order }) => {
  setLocale('en');
  useAuthStore.setState({
    user: reader('reader'), authStatus: 'authenticated', fetchMe: () => Promise.resolve(),
  });
  const gates = { A: deferred<void>(), B: deferred<void>() };
  const visible = { reader: order === 'refetch' ? [accepted] : [...books], other: [...books] };
  const calls: Book[] = [];
  let catalogReads = 0;
  let acceptedSettled = false;
  const notices: Array<['success' | 'error', string]> = [];
  const expectedNotices: typeof notices = [];
  vi.mocked(toast.success).mockImplementation(message => { notices.push(['success', String(message)]); return ''; });
  vi.mocked(toast.error).mockImplementation(message => { notices.push(['error', String(message)]); return ''; });

  const recovery = readers.flatMap(id => Object.entries(ids).flatMap(([book, novelId]) => [
    {
      id, book, key: worldSourceStorageKey(id, novelId),
      value: JSON.stringify({
        idempotencyKey: novelId,
        request: { expected_turn_number: 0, expected_source_chapter: 1, target_chapter: 2 },
      }),
    },
    {
      id, book, key: worldTurnPendingStorageKey(id, novelId),
      value: JSON.stringify({
        idempotencyKey: novelId, expectedTurnNumber: 0,
        action: { kind: 'investigate', intent: `Inspect shelf book ${book}`, target_id: null },
      }),
    },
  ]));
  for (const { key, value } of recovery) sessionStorage.setItem(key, value);

  apiClient.defaults.adapter = async config => {
    const response = (status: number, data: unknown): AxiosResponse => ({ status, data, config, headers: {}, statusText: '' });
    if (config.method === 'get' && config.url === '/setup/status') {
      return response(200, { contract: 4, configured: true, admin_configured: true, llm_configured: false });
    }
    if (config.method === 'get' && config.url === '/novels/catalog') {
      catalogReads++;
      return response(200, []);
    }
    const principal = useAuthStore.getState().user?.id;
    if (principal !== 'reader' && principal !== 'other') throw new Error('Unexpected mocked reader');
    if (config.method === 'get' && config.url === '/novels') {
      return response(200, visible[principal].map(book => ({
        id: ids[book], title: shown(book), status: 'ready', total_chapters: 3, updated_at: '2026-01-01T00:00:00Z',
      })));
    }
    const book = books.find(candidate => config.url === `/novels/${ids[candidate]}`);
    if (config.method !== 'delete' || !book || principal !== 'reader') {
      throw new Error('Unexpected mocked removal');
    }
    calls.push(book);
    await gates[book].promise;
    if (book !== accepted) {
      throw new AxiosError(failure, 'ERR_BAD_RESPONSE', config, undefined, response(500, { error: failure }));
    }
    visible[principal] = visible[principal].filter(candidate => candidate !== book);
    return response(204, undefined);
  };

  let navigate!: ReturnType<typeof useNavigate>;
  function RoutedShelf() {
    useNovelCatalog();
    navigate = useNavigate();
    return <AppRoutes />;
  }
  const shelfLoaded = deferred<void>();
  const stopObserving = queryClient.getQueryCache().subscribe(event => {
    const [entity, key] = event.query.queryKey;
    if (entity === 'novels' && key === 'list' && event.query.state.status === 'success') {
      shelfLoaded.resolve();
    }
  });
  try {
    await act(async () => {
      render(
        <QueryClientProvider client={queryClient}>
          <MemoryRouter initialEntries={['/shelf']}><RoutedShelf /></MemoryRouter>
        </QueryClientProvider>,
      );
    });
    await act(async () => { await shelfLoaded.promise; });
  } finally {
    stopObserving();
  }
  const click = async (book: Book, count: number) => {
    const button = await screen.findByLabelText(removeLabel(book));
    await act(async () => { fireEvent.click(button); });
    await waitFor(() => expect(calls).toHaveLength(count));
    expect(calls[calls.length - 1]).toBe(book);
    return button;
  };
  const settle = async (book: Book, remaining: number, ownerPresent = true, oldButton?: HTMLElement) => {
    const readsBefore = catalogReads;
    await act(async () => {
      if (!oldButton) {
        gates[book].resolve();
        return;
      }

      const cache = queryClient.getMutationCache();
      const pending = cache.findAll({ status: 'pending' });
      expect(pending).toHaveLength(1);
      const [removal] = pending;
      expect(removal.state.variables).toBe(ids[book]);
      const inWindow = deferred<{
        status: 'success' | 'error';
        reader: string | undefined;
        attached: boolean;
        notices: typeof notices;
      }>();
      const unsubscribe = cache.subscribe(event => {
        if (event.type !== 'updated' || event.mutation !== removal) return;
        const status = event.action.type;
        if (status !== 'success' && status !== 'error') return;
        // The terminal dispatch precedes the UI's await continuation.
        queueMicrotask(() => {
          // The continuation is already queued. Sample before scheduling the store update's commit.
          queueMicrotask(() => inWindow.resolve({
            status,
            reader: useAuthStore.getState().user?.id,
            attached: oldButton.isConnected,
            notices: [...notices],
          }));
          useAuthStore.setState({ user: reader('other') });
        });
      });
      try {
        expect(oldButton.isConnected).toBe(true);
        gates[book].resolve();
        const sample = await inWindow.promise;
        expect({ status: sample.status, reader: sample.reader, attached: sample.attached }).toEqual({
          status: 'success', reader: 'other', attached: true,
        });
        expect.soft(sample.notices).toEqual([]);
      } finally {
        unsubscribe();
      }
    });
    await waitFor(() => {
      expect(queryClient.isMutating()).toBe(remaining);
      expect(queryClient.isFetching()).toBe(0);
    });
    if (ownerPresent) expectedNotices.push(book === accepted ? ['success', success] : ['error', failure]);
    expect.soft(notices).toEqual(expectedNotices);
    expect(catalogReads).toBe(readsBefore + (book === accepted ? 1 : 0));
    if (book === accepted) acceptedSettled = true;
    for (const marker of recovery) {
      const cleared = acceptedSettled && marker.id === 'reader' && marker.book === accepted;
      expect.soft(sessionStorage.getItem(marker.key)).toBe(cleared ? null : marker.value);
    }
  };

  const firstButton = await click(order === 'refetch' ? accepted : 'A', 1);
  await waitFor(() => {
    expect(catalogReads).toBeGreaterThan(0);
    expect(queryClient.isFetching()).toBe(0);
  });
  if (order === 'refetch') {
    visible.reader = [];
    await act(async () => { await queryClient.refetchQueries({ type: 'active' }); });
    await screen.findByText('Your shelf is empty');
    expect(screen.queryByLabelText(removeLabel(accepted))).toBeNull();
    expect(queryClient.isMutating()).toBe(1);
    await settle(accepted, 0);
  } else if (order === 'navigate') {
    await act(async () => { navigate(`/reader/${ids.C}`); });
    await screen.findByText('Reader destination');
    await settle('A', 0, false);
  } else if (order === 'switch') {
    await act(async () => { useAuthStore.setState({ user: reader('other') }); });
    await settle('A', 0, false);
    await screen.findByLabelText(removeLabel('A'));
    expect.soft(firstButton.isConnected).toBe(false);
  } else if (order === 'handoff') {
    await settle('A', 0, false, firstButton);
    await screen.findByLabelText(removeLabel('B'));
    expect(firstButton.isConnected).toBe(false);
  } else if (order === 'sequential') {
    await settle('A', 0);
    await click('B', 2);
    await settle('B', 0);
  } else {
    await click('B', 2);
    expect(queryClient.isMutating()).toBe(2);
    const [first, second] = order === 'AB' ? books : ['B', 'A'] as const;
    await settle(first, 1);
    await settle(second, 0);
  }
  if (order === 'AB' || order === 'BA' || order === 'sequential') {
    await waitFor(() => expect(screen.queryByLabelText(removeLabel(accepted))).toBeNull());
    expect(screen.getByLabelText(removeLabel(accepted === 'A' ? 'B' : 'A'))).toBeTruthy();
  }
});
