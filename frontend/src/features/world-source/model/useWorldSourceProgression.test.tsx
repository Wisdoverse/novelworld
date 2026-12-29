import { beforeEach as beforeLocaleTest } from 'vitest';
import { setLocale } from '@/shared/lib/i18n';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useEffect, type PropsWithChildren } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { OpenWorldView, ReadingProgress, WorldSourceConfirmation } from '@/shared/types';
import { useWorldSourceProgression } from './useWorldSourceProgression';
import { narrativeKeys, useOpenWorld } from '@/entities/narrative';
import { apiClient } from '@/shared/api/client';
import { readPendingWorldSource, storePendingWorldSource, type PendingWorldSource } from '@/shared/lib/worldSourceStorage';
import { worldTurnPendingStorageKey } from '@/shared/lib/worldTurnStorage';

const api = vi.hoisted(() => ({ advance: vi.fn(), progress: vi.fn(), source: vi.fn(), world: vi.fn(), confirm: vi.fn(), savedProgress: vi.fn() }));
vi.mock('@/entities/reading-progress', () => ({
  advanceReadingProgress: api.advance, fetchReadingProgress: api.progress, fetchSavedReadingProgress: api.savedProgress,
  readingProgressKeys: { detail: (id: string) => ['reading-progress', id] },
}));
vi.mock('@/entities/narrative', async importOriginal => ({
  ...await importOriginal<typeof import('@/entities/narrative')>(),
  advanceWorldSource: api.source, fetchOpenWorld: api.world, confirmWorldSource: api.confirm,
  narrativeKeys: { openWorld: (id: string) => ['narrative', id, 'open-world'], worldState: (id: string) => ['narrative', id, 'world-state'] },
}));
const progress = { user_id: 'user', novel_id: 'novel', current_chapter: 1, reader_identity_type: 'self' } as ReadingProgress;
const view = {
  player: { user_id: 'user', novel_id: 'novel' },
  world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' },
  session: { turn_number: 19, entry_context: { unlocked_through_chapter: 1 } },
} as OpenWorldView;
const expanded = { ...view, session: { ...view.session, source_context: { ...view.session.entry_context, unlocked_through_chapter: 2 } } };
const terminalTurn = {
  ...view,
  journal: [{ turn_id: 'turn-19', turn_number: 19, expected_source_chapter: 1, memory_projection_status: 'saved' }],
  session: { ...view.session, canonical_events: [] },
} as unknown as OpenWorldView;
function awaitingTurnSource() {
  return {
    idempotencyKey: 'a733c562-44d3-4ae0-83b8-33a28c7be35a',
    awaitingTurn: true,
    request: { expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 },
  };
}

let client: QueryClient;
function wrapper({ children }: PropsWithChildren) { return <QueryClientProvider client={client}>{children}</QueryClientProvider>; }
function deferred() {
  let resolve!: (value: unknown) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise((settle, fail) => { resolve = settle; reject = fail; });
  return { promise, resolve, reject };
}

describe('world source authority recovery', () => {
  beforeEach(() => {
    vi.resetAllMocks(); window.sessionStorage.clear();
    client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    api.advance.mockResolvedValue({ ...progress, current_chapter: 2 });
    api.source.mockResolvedValue({ operation_id: 'operation', previous_source_chapter: 1, source_chapter: 2, view: expanded });
    api.progress.mockResolvedValue({ ...progress, current_chapter: 2 });
    api.savedProgress.mockResolvedValue({ ...progress, current_chapter: 2 });
  });
  it('keeps committed metadata and retries the current world with read-only confirmation', async () => {
    api.savedProgress.mockRejectedValueOnce(new Error('offline'));
    const navigate = vi.fn();
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate }), { wrapper });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(hook.result.current.isConfirming || hook.result.current.isPending).toBe(false));
    expect(hook.result.current.locked).toBe(true);
    expect(navigate).not.toHaveBeenCalled();
    const stored = readPendingWorldSource('user', 'novel');
    expect(stored?.request).toEqual({ expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 });
    expect(stored?.result).toEqual({ operation_id: 'operation', previous_source_chapter: 1, source_chapter: 2 });
    api.confirm.mockResolvedValue({
      operation_id: stored?.idempotencyKey, expected_turn_number: 19, previous_source_chapter: 1, source_chapter: 2,
    });
    api.world.mockResolvedValue({
      ...terminalTurn, session: expanded.session,
      world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' },
    });
    api.savedProgress.mockResolvedValue({ ...progress, current_chapter: 3 });
    await act(async () => hook.result.current.recover());
    expect(api.source).toHaveBeenCalledOnce();
    expect(api.advance).toHaveBeenCalledOnce();
    expect(navigate).toHaveBeenCalledWith('/reader/novel/3#latest-world-narrative');
  });
  it('refreshes authoritative turn recovery after busy without discarding the source request', async () => {
    api.source.mockRejectedValue({ isAxiosError: true, response: { status: 409, data: { error: { code: 'world_source_busy' } } } });
    const recovery = { ...terminalTurn, world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' }, recoverable_turn: { turn_id: 'original', action: { kind: 'travel', target_id: 'tower', intent: 'continue original' }, expected_turn_number: 19, expected_source_chapter: 1 } };
    api.world.mockResolvedValue(recovery);
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    expect(api.world).toHaveBeenCalledOnce();
    expect(client.getQueryData(['narrative', 'novel', 'open-world'])).toEqual(recovery);
    expect(hook.result.current.locked).toBe(true);
    expect(readPendingWorldSource('user', 'novel')?.request).toEqual({ expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 });
    expect(readPendingWorldSource('user', 'novel')?.terminal).not.toBe(true);
  });

  it.each([
    { order: 'early', outcome: 'recoverable' },
    { order: 'late', outcome: 'recoverable' },
    { order: 'early', outcome: 'projection' },
    { order: 'late', outcome: 'projection' },
    { order: 'late', outcome: 'failed' },
  ])('preserves Busy recovery with $order bootstrap and $outcome read', async ({ order, outcome }) => {
    const scope = { user_id: progress.user_id, novel_id: progress.novel_id };
    client.setDefaultOptions({ queries: { retry: false, staleTime: 30_000 } });
    const pending = awaitingTurnSource();
    storePendingWorldSource(scope.user_id, scope.novel_id, pending);
    const turnId = 'ed8cbd3f-a179-4108-8525-cb99eec065f9';
    const before = {
      ...terminalTurn, player: { ...terminalTurn.player, ...scope }, journal: [],
      world_state: { ...scope, updated_at: '2026-11-29T11:00:00Z', state: { choices: [], world_events: [] } },
    } as OpenWorldView;
    const recovery: OpenWorldView = outcome === 'projection'
      ? { ...before, journal: [{ ...terminalTurn.journal[0], turn_id: turnId, memory_projection_status: 'pending' }] }
      : { ...before, recoverable_turn: { turn_id: turnId, action: { kind: 'travel', target_id: 'tower', intent: 'continue original' }, expected_turn_number: 19, expected_source_chapter: 1 } };
    const bootstrap = deferred();
    const refreshed = deferred();
    const get = vi.spyOn(apiClient, 'get').mockImplementation(() => bootstrap.promise as ReturnType<typeof apiClient.get>);
    api.world.mockReturnValue(refreshed.promise);
    api.source.mockRejectedValue({
      isAxiosError: true, response: { status: 409, data: { error: { code: 'world_source_busy' } } },
    });
    const navigate = vi.fn();
    const hook = renderHook(() => {
      const source = useWorldSourceProgression({ novelId: scope.novel_id, progress, routeChapter: 2, navigate });
      const world = useOpenWorld(scope.novel_id, scope.user_id, Boolean(source.locked && !source.isPending && source.pending?.awaitingTurn));
      return { source, world };
    }, { wrapper });
    const worldKey = narrativeKeys.openWorld(scope.novel_id);
    const worldStateKey = narrativeKeys.worldState(scope.novel_id);
    try {
      await waitFor(() => expect(get).toHaveBeenCalledOnce());
      if (order === 'early') {
        await act(async () => bootstrap.resolve({ data: before }));
        expect(client.getQueryData(worldKey)).toEqual(before);
      }
      let retry!: Promise<void>;
      act(() => { retry = hook.result.current.source.recover(); });
      await waitFor(() => expect(api.world).toHaveBeenCalledOnce());
      await act(async () => {
        if (outcome === 'failed') refreshed.reject(new Error('offline'));
        else refreshed.resolve(recovery);
        await retry;
      });
      if (outcome !== 'failed') expect(client.getQueryData(worldKey)).toEqual(recovery);
      if (order === 'late') await act(async () => bootstrap.resolve({ data: before }));
      await waitFor(() => expect(client.isFetching({ queryKey: worldKey, exact: true })).toBe(0));
      expect(hook.result.current.source.locked).toBe(true);
      expect(hook.result.current.source.errorNotice).toEqual({ key: 'The previous action is still being confirmed. The next scene cannot be admitted yet. Retry the original request later.' });
      expect(readPendingWorldSource(scope.user_id, scope.novel_id)).toEqual(pending);
      expect(api.source).toHaveBeenCalledExactlyOnceWith(scope.novel_id, pending.request, pending.idempotencyKey);
      expect(api.advance).toHaveBeenCalledOnce();
      expect(api.confirm).not.toHaveBeenCalled();
      expect(navigate).not.toHaveBeenCalled();
      expect(get).toHaveBeenCalledOnce();
      expect(client.getQueryData(worldStateKey)).toEqual(outcome === 'failed' ? undefined : recovery.world_state);
      expect(client.getQueryData(worldKey)).toEqual(outcome === 'failed' ? before : recovery);
    } finally {
      hook.unmount();
      client.clear();
      get.mockRestore();
    }
  });

  it.each(['early', 'late'])('keeps a successful source recovery with %s bootstrap', async order => {
    const scope = { user_id: progress.user_id, novel_id: progress.novel_id };
    const saved = { ...progress, current_chapter: 2 };
    const pending = awaitingTurnSource();
    storePendingWorldSource(scope.user_id, scope.novel_id, pending);
    client.setDefaultOptions({ queries: { retry: false, staleTime: 30_000 } });
    const before = {
      ...terminalTurn,
      session: { ...terminalTurn.session, source_context: terminalTurn.session.entry_context },
      world_state: { ...scope, updated_at: '2026-11-29T11:00:00Z', state: { choices: [], world_events: [] } },
    } as OpenWorldView;
    const committed = {
      ...before,
      session: { ...before.session, source_context: expanded.session.source_context },
      world_state: { ...before.world_state, updated_at: '2026-11-29T11:00:01Z' },
    };
    const bootstrap = deferred();
    const get = vi.spyOn(apiClient, 'get').mockImplementation(() => bootstrap.promise as ReturnType<typeof apiClient.get>);
    api.source.mockReset().mockResolvedValueOnce({
      operation_id: pending.idempotencyKey, previous_source_chapter: 1, source_chapter: 2, view: committed,
    }).mockReturnValue(deferred().promise);
    const navigate = vi.fn();
    const hook = renderHook(() => {
      const source = useWorldSourceProgression({ novelId: scope.novel_id, progress: saved, routeChapter: 2, navigate });
      const world = useOpenWorld(scope.novel_id, scope.user_id, !source.locked || Boolean(!source.isPending && source.pending?.awaitingTurn));
      useEffect(() => {
        if (world.data && !world.isFetching && !world.isError && !source.locked) {
          source.advanceIfReady(world.data, 5);
        }
      });
      return { source, world };
    }, { wrapper });
    const worldKey = narrativeKeys.openWorld(scope.novel_id);
    const releaseBootstrap = async () => {
      await act(async () => bootstrap.resolve({ data: before }));
      await waitFor(() => expect(hook.result.current.world.isFetching).toBe(false));
    };
    try {
      await waitFor(() => expect(get).toHaveBeenCalledOnce());
      expect(hook.result.current.source.locked).toBe(true);
      if (order === 'early') {
        await releaseBootstrap();
        expect(client.getQueryData(worldKey)).toEqual(before);
      }

      await act(async () => hook.result.current.source.recover());
      await waitFor(() => expect(hook.result.current.source.locked).toBe(false));
      expect(readPendingWorldSource(scope.user_id, scope.novel_id)).toBeNull();
      expect(navigate).toHaveBeenCalledExactlyOnceWith('/reader/novel/2#latest-world-narrative');
      expect(client.getQueryData(worldKey)).toEqual(committed);
      expect(api.source).toHaveBeenCalledExactlyOnceWith(scope.novel_id, pending.request, pending.idempotencyKey);

      if (order === 'late') await releaseBootstrap();

      expect.soft(client.getQueryData<OpenWorldView>(worldKey)?.session.source_context?.unlocked_through_chapter).toBe(2);
      expect.soft(client.getQueryData(narrativeKeys.worldState(scope.novel_id))).toEqual(committed.world_state);
      expect.soft(api.source).toHaveBeenCalledExactlyOnceWith(scope.novel_id, pending.request, pending.idempotencyKey);
      expect.soft(hook.result.current.source.locked).toBe(false);
      expect.soft(readPendingWorldSource(scope.user_id, scope.novel_id)).toBeNull();
    } finally {
      hook.unmount();
      client.clear();
      get.mockRestore();
    }
  });

  it.each(['route key', 'identity', 'unmount', 'preexisting character', 'cached character', 'preexisting equal', 'preexisting rewind', 'saved rewind', 'turn', 'source', 'state timestamp', 'view timestamp', 'equal'] as const)(
    'rechecks successful recovery after cancellation with %s', async fence => {
      const now = '2026-11-29T11:00:00.123100Z';
      const incoming = { ...expanded, world_state: { ...expanded.world_state, updated_at: now } };
      const later = '2026-11-29T11:00:00.123100001Z';
      const saved = { ...progress, current_chapter: 2, last_read_at: now };
      const pending = awaitingTurnSource();
      storePendingWorldSource('user', 'novel', pending);
      api.savedProgress.mockResolvedValue(saved);
      const result = { operation_id: pending.idempotencyKey, previous_source_chapter: 1, source_chapter: 2 };
      api.source.mockResolvedValue({ ...result, view: incoming });

      const cancelled = deferred();
      const release = deferred();
      const cancel = client.cancelQueries.bind(client);
      const spy = vi.spyOn(client, 'cancelQueries').mockImplementation(async filters => {
        await cancel(filters);
        if (filters?.queryKey?.[2] === 'world-state') {
          cancelled.resolve(undefined);
          await release.promise;
        }
      });
      const navigate = vi.fn();
      const hook = renderHook(({ routeKey, identity }: { routeKey: string; identity: ReadingProgress['reader_identity_type'] }) =>
        useWorldSourceProgression({ novelId: 'novel', progress: { ...saved, reader_identity_type: identity }, routeChapter: 2, routeKey, navigate }),
        { wrapper, initialProps: { routeKey: 'original', identity: 'self' } });
      const progressKey = ['reading-progress', 'novel'];
      const worldKey = narrativeKeys.openWorld('novel');
      const stateKey = narrativeKeys.worldState('novel');
      const cachedProgress: ReadingProgress = fence === 'saved rewind' || fence === 'preexisting rewind'
        ? { ...saved, current_chapter: 1, last_read_at: later }
        : fence === 'preexisting character' || fence === 'cached character'
          ? { ...saved, reader_identity_type: 'character', reader_character_id: 'character' }
          : saved;
      const cachedWorld = { ...incoming, world_state: { ...incoming.world_state, updated_at: fence === 'view timestamp' ? later : now }, session: {
        ...expanded.session, turn_number: fence === 'turn' ? 20 : 19,
        source_context: { ...expanded.session.source_context, unlocked_through_chapter: fence === 'source' ? 3 : 2 },
      } };
      const cachedState = fence === 'state timestamp' ? { ...incoming.world_state, updated_at: later } : incoming.world_state;
      try {
        if (fence === 'preexisting equal') client.setQueryData(progressKey, cachedProgress);
        if (fence === 'preexisting rewind' || fence === 'preexisting character') {
          client.setQueryData(progressKey, cachedProgress);
          release.resolve(undefined);
          await act(async () => hook.result.current.recover());
          expect.soft(spy).not.toHaveBeenCalled();
          expect.soft(navigate).not.toHaveBeenCalled();
          expect.soft(client.getQueryData(progressKey)).toEqual(cachedProgress);
          expect.soft(readPendingWorldSource('user', 'novel')).toMatchObject({ idempotencyKey: pending.idempotencyKey, result });
          return;
        }
        let recovery!: Promise<void>;
        act(() => { recovery = hook.result.current.recover(); });
        await waitFor(() => expect(spy).toHaveBeenCalledTimes(3));
        await act(async () => { await cancelled.promise; });
        expect(spy.mock.calls.map(([filters]) => filters)).toEqual(
          [progressKey, worldKey, stateKey].map(queryKey => ({ queryKey, exact: true })),
        );
        act(() => {
          client.setQueryData(progressKey, cachedProgress);
          client.setQueryData(worldKey, cachedWorld);
          client.setQueryData(stateKey, cachedState);
        });
        if (fence === 'route key') hook.rerender({ routeKey: 'changed', identity: 'self' });
        if (fence === 'identity') hook.rerender({ routeKey: 'original', identity: 'character' });
        if (fence === 'unmount') hook.unmount();
        await act(async () => { release.resolve(undefined); await recovery; });

        expect(api.source).toHaveBeenCalledExactlyOnceWith('novel', pending.request, pending.idempotencyKey);
        if (fence === 'equal' || fence === 'preexisting equal') {
          expect(navigate).toHaveBeenCalledExactlyOnceWith('/reader/novel/2#latest-world-narrative');
          expect(readPendingWorldSource('user', 'novel')).toBeNull();
        } else {
          expect.soft(navigate).not.toHaveBeenCalled();
          expect.soft(readPendingWorldSource('user', 'novel')).toMatchObject({ idempotencyKey: pending.idempotencyKey, request: pending.request, result });
          expect.soft(client.getQueryData(progressKey)).toEqual(cachedProgress);
          expect(client.getQueryData(worldKey)).toEqual(cachedWorld);
          expect(client.getQueryData(stateKey)).toEqual(cachedState);
        }
      } finally {
        release.resolve(undefined);
        hook.unmount();
        spy.mockRestore();
        client.clear();
      }
    },
  );

  it.each(['player', 'world_state'] as const)('does not publish a successful response with foreign %s', async field => {
    const saved = { ...progress, current_chapter: 2 };
    const pending = awaitingTurnSource();
    storePendingWorldSource('user', 'novel', pending);
    const result = { operation_id: pending.idempotencyKey, previous_source_chapter: 1, source_chapter: 2 };
    api.source.mockResolvedValue({ ...result, view: { ...expanded, [field]: { ...expanded[field], user_id: 'other' } } });
    const cancel = vi.spyOn(client, 'cancelQueries');
    const navigate = vi.fn();
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: saved, routeChapter: 2, navigate }), { wrapper });
    try {
      await act(async () => hook.result.current.recover());
      expect(cancel).not.toHaveBeenCalled();
      expect(navigate).not.toHaveBeenCalled();
      expect(client.getQueryData(narrativeKeys.openWorld('novel'))).toBeUndefined();
      expect(readPendingWorldSource('user', 'novel')).toMatchObject({ idempotencyKey: pending.idempotencyKey, request: pending.request, result });
    } finally {
      hook.unmount();
      client.clear();
      cancel.mockRestore();
    }
  });

  it.each(['turn', 'source', 'world timestamp', 'state timestamp', 'player scope', 'world scope'] as const)(
    'preserves existing Busy recovery caches when %s blocks publication', async fence => {
      const current = {
        ...terminalTurn,
        world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' },
      } as OpenWorldView;
      const updatedState = { ...current.world_state, updated_at: '2026-11-29T11:01:00Z' };
      const cachedWorld = fence === 'turn' ? { ...current, session: { ...current.session, turn_number: 20 } }
        : fence === 'source' ? { ...current, session: expanded.session }
        : fence === 'world timestamp' ? { ...current, world_state: updatedState } : current;
      const cachedState = fence === 'state timestamp' ? updatedState : current.world_state;
      const incoming = fence === 'player scope' ? { ...current, player: { ...current.player, user_id: 'other' } }
        : fence === 'world scope' ? { ...current, world_state: { ...current.world_state, novel_id: 'other' } }
          : { ...current, journal: [] };
      const worldKey = narrativeKeys.openWorld('novel');
      const worldStateKey = narrativeKeys.worldState('novel');
      client.setQueryData(worldKey, cachedWorld);
      client.setQueryData(worldStateKey, cachedState);
      api.world.mockResolvedValue(incoming);
      api.source.mockRejectedValue({
        isAxiosError: true, response: { status: 409, data: { error: { code: 'world_source_busy' } } },
      });
      const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
      act(() => hook.result.current.start(view));
      await waitFor(() => expect(hook.result.current.isPending).toBe(false));
      expect(api.world).toHaveBeenCalledOnce();
      expect(client.getQueryData(worldKey)).toEqual(cachedWorld);
      expect(client.getQueryData(worldStateKey)).toEqual(cachedState);
      expect(hook.result.current.locked).toBe(true);
      expect(readPendingWorldSource('user', 'novel')?.idempotencyKey).toBe(api.source.mock.calls[0][2]);
    },
  );

  it.each(['reader', 'book', 'identity'] as const)('withholds Busy publication after cancellation if %s changes', async changed => {
    const cancellation = deferred();
    const cancel = vi.spyOn(client, 'cancelQueries').mockImplementation(async () => { await cancellation.promise; });
    api.source.mockRejectedValue({
      isAxiosError: true, response: { status: 409, data: { error: { code: 'world_source_busy' } } },
    });
    api.world.mockResolvedValue({
      ...terminalTurn, world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' },
    });
    const hook = renderHook(({ reading }) => useWorldSourceProgression({
      novelId: reading.novel_id, progress: reading, routeChapter: 1, navigate: vi.fn(),
    }), { wrapper, initialProps: { reading: progress } });
    try {
      act(() => hook.result.current.start(view));
      await waitFor(() => expect(cancel).toHaveBeenCalledTimes(2));
      const pending = readPendingWorldSource('user', 'novel');
      expect(pending?.awaitingTurn).toBe(true);
      hook.rerender({ reading: {
        ...progress,
        ...(changed === 'reader' && { user_id: 'other' }),
        ...(changed === 'book' && { novel_id: 'other' }),
        ...(changed === 'identity' && { reader_identity_type: 'character' as const }),
      } });
      await act(async () => cancellation.resolve(undefined));
      expect(readPendingWorldSource('user', 'novel')).toEqual(pending);
      expect(client.getQueryData(narrativeKeys.openWorld('novel'))).toBeUndefined();
      expect(client.getQueryData(narrativeKeys.worldState('novel'))).toBeUndefined();
    } finally {
      cancel.mockRestore();
    }
  });

  it('stops before source admission when the fresh progress snapshot shows an other-tab rewind', async () => {
    api.savedProgress.mockResolvedValue({ ...progress, current_chapter: 1 });
    const cached = { ...progress, current_chapter: 2 };
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: cached, routeChapter: 2, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    expect(api.savedProgress).toHaveBeenCalledWith('novel');
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
    expect(readPendingWorldSource('user', 'novel')?.terminal).toBe(true);
    expect(hook.result.current.error).toContain('自动接续已暂停');
  });

  it('switches a saved local source error without repeating the operation or changing its key', async () => {
    api.savedProgress.mockResolvedValue({ ...progress, current_chapter: 1 });
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: { ...progress, current_chapter: 2 }, routeChapter: 2, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    const saved = readPendingWorldSource('user', 'novel');
    expect(hook.result.current.error).toContain('自动接续已暂停');
    act(() => setLocale('en'));
    expect(hook.result.current.error).toContain('Automatic continuation paused');
    expect(readPendingWorldSource('user', 'novel')).toEqual(saved);
    expect(hook.result.current.locked).toBe(true);
    expect(api.savedProgress).toHaveBeenCalledOnce();
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
  });

  it('preserves an opaque server error while switching the interface language', async () => {
    const message = '服务端原样消息 {p0} $&';
    api.source.mockRejectedValue({ isAxiosError: true, response: { status: 500, data: { error: { code: 'server_error', message } } } });
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    const key = hook.result.current.pending?.idempotencyKey;
    act(() => setLocale('en'));
    expect(hook.result.current.error).toBe(message);
    expect(hook.result.current.pending?.idempotencyKey).toBe(key);
    expect(api.source).toHaveBeenCalledOnce();
  });

  it('stops before source admission when fresh progress has switched to a character identity', async () => {
    const characterProgress = { ...progress, reader_identity_type: 'character' as const, reader_character_id: 'character' };
    api.savedProgress.mockResolvedValue(characterProgress);
    const navigate = vi.fn();
    const hook = renderHook(({ current }) => useWorldSourceProgression({ novelId: 'novel', progress: current, routeChapter: 1, navigate }), { wrapper, initialProps: { current: progress } });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
    expect(readPendingWorldSource('user', 'novel')?.terminal).toBe(true);
    expect(readPendingWorldSource('user', 'novel')?.notDispatched).toBe(true);
    hook.rerender({ current: characterProgress });
    await waitFor(() => expect(hook.result.current.locked).toBe(false));
    expect(readPendingWorldSource('user', 'novel')).toBeNull();
    expect(navigate).not.toHaveBeenCalled();
  });

  it('keeps the unsent lock until a character rewind route has actually synchronized', async () => {
    const characterProgress = { ...progress, reader_identity_type: 'character' as const, reader_character_id: 'character' };
    api.savedProgress.mockResolvedValue(characterProgress);
    const navigate = vi.fn();
    const hook = renderHook(({ current, route }) => useWorldSourceProgression({ novelId: 'novel', progress: current, routeChapter: route, navigate }), {
      wrapper, initialProps: { current: { ...progress, current_chapter: 3 }, route: 3 },
    });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    hook.rerender({ current: characterProgress, route: 3 });
    expect(navigate).toHaveBeenCalledWith('/reader/novel/1');
    expect(hook.result.current.locked).toBe(true);
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
    hook.rerender({ current: characterProgress, route: 1 });
    await waitFor(() => expect(hook.result.current.locked).toBe(false));
    expect(readPendingWorldSource('user', 'novel')).toBeNull();
  });

  it('keeps an unknown older source outcome locked after a character identity switch', async () => {
    api.source.mockRejectedValue(new Error('response lost'));
    const hook = renderHook(({ current }) => useWorldSourceProgression({ novelId: 'novel', progress: current, routeChapter: 1, navigate: vi.fn() }), { wrapper, initialProps: { current: progress } });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    hook.rerender({ current: { ...progress, reader_identity_type: 'character', reader_character_id: 'character' } });
    expect(hook.result.current.locked).toBe(true);
    expect(readPendingWorldSource('user', 'novel')?.notDispatched).not.toBe(true);
  });

  it('does not call source when the guarded owner advance reports a concurrent progress change', async () => {
    api.advance.mockRejectedValue({
      isAxiosError: true,
      response: { status: 409, data: { error: { code: 'reading_progress_changed' } } },
    });
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    expect(api.progress).toHaveBeenCalledWith('novel');
    expect(api.advance).toHaveBeenCalledWith('novel', 2, 2);
    expect(api.source).not.toHaveBeenCalled();
    expect(readPendingWorldSource('user', 'novel')?.terminal).not.toBe(true);
  });

  it('does not send the old principal source command after its mount disappears', async () => {
    const unlock = deferred(); api.advance.mockReturnValue(unlock.promise);
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(api.advance).toHaveBeenCalledOnce());
    hook.unmount();
    await act(async () => unlock.resolve({ ...progress, current_chapter: 2 }));
    expect(api.source).not.toHaveBeenCalled();
    expect(client.getQueryData(['narrative', 'novel', 'open-world'])).toBeUndefined();
  });
  it('wakes a cached book after the previous flight ends and keeps the previous book recoverable', async () => {
    const unlock = deferred();
    api.advance.mockReturnValueOnce(unlock.promise);
    api.savedProgress.mockImplementation(async (id: string) => ({ ...progress, novel_id: id, current_chapter: 2 }));
    api.source.mockImplementation(async (id: string) => ({ operation_id: id, previous_source_chapter: 1, source_chapter: 2,
      view: { ...expanded, player: { ...terminalTurn.player, novel_id: id },
        world_state: { ...expanded.world_state, novel_id: id } },
    }));
    const navigate = vi.fn();
    const hook = renderHook(({ id }) => {
      const controller = useWorldSourceProgression({ novelId: id, progress: { ...progress, novel_id: id }, routeChapter: 1, navigate });
      useEffect(() => controller.advanceIfReady({ ...terminalTurn, player: { ...terminalTurn.player, novel_id: id } }, 5), [id, controller.advanceIfReady]);
      return controller;
    }, { wrapper, initialProps: { id: 'novel' } });
    await waitFor(() => expect(api.advance).toHaveBeenCalledOnce());
    const original = readPendingWorldSource('user', 'novel');
    hook.rerender({ id: 'other' });
    expect(api.advance).toHaveBeenCalledOnce();
    await act(async () => unlock.resolve({ ...progress, current_chapter: 2 }));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    expect(api.source.mock.calls[0][0]).toBe('other');
    expect(client.getQueryData(['narrative', 'novel', 'open-world'])).toBeUndefined();
    expect(readPendingWorldSource('user', 'novel')).toEqual(original);
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    hook.rerender({ id: 'novel' });
    expect(hook.result.current.locked).toBe(true);
    await waitFor(() => expect(hook.result.current.isConfirming).toBe(false));
    expect(hook.result.current.isPending).toBe(false);
    await act(async () => hook.result.current.recover());
    expect(api.source.mock.calls[1]).toEqual(['novel', original?.request, original?.idempotencyKey]);
  });
  it('preserves the exact older source key when a recovery progress guard rejects', async () => {
    api.source.mockRejectedValueOnce(new Error('response lost'));
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    const original = readPendingWorldSource('user', 'novel');
    api.advance.mockRejectedValueOnce({ isAxiosError: true,
      response: { status: 409, data: { error: { code: 'reading_progress_changed' } } },
    });
    await act(async () => hook.result.current.recover());
    expect(readPendingWorldSource('user', 'novel')?.idempotencyKey).toBe(original?.idempotencyKey);
    expect(readPendingWorldSource('user', 'novel')?.terminal).not.toBe(true);
    expect(readPendingWorldSource('user', 'novel')?.notDispatched).not.toBe(true);
    expect(api.source).toHaveBeenCalledOnce();
    await act(async () => hook.result.current.recover());
    expect(api.source.mock.calls[1]).toEqual(api.source.mock.calls[0]);
  });
  it('keeps an older unknown key nonterminal when recovery observes a character identity', async () => {
    api.source.mockRejectedValueOnce(new Error('response lost'));
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    const original = readPendingWorldSource('user', 'novel');
    api.progress.mockResolvedValue({ ...progress, reader_identity_type: 'character', reader_character_id: 'character' });
    await act(async () => hook.result.current.recover());
    expect(readPendingWorldSource('user', 'novel')?.idempotencyKey).toBe(original?.idempotencyKey);
    expect(readPendingWorldSource('user', 'novel')?.terminal).not.toBe(true);
    expect(readPendingWorldSource('user', 'novel')?.notDispatched).not.toBe(true);
    expect(api.source).toHaveBeenCalledOnce();
    api.progress.mockResolvedValue({ ...progress, current_chapter: 2 });
    await act(async () => hook.result.current.recover());
    expect(api.source.mock.calls[1]).toEqual(api.source.mock.calls[0]);
  });
  it('does not refill private world caches from an old source response after unmount', async () => {
    const commit = deferred(); api.source.mockReturnValue(commit.promise);
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.start(view));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    hook.unmount(); client.clear();
    await act(async () => commit.resolve({ operation_id: 'operation', previous_source_chapter: 1, source_chapter: 2, view: expanded }));
    expect(api.progress).toHaveBeenCalledOnce();
    expect(api.savedProgress).not.toHaveBeenCalled();
    expect(client.getQueryData(['narrative', 'novel', 'open-world'])).toBeUndefined();
  });
});

describe('automatic world source progression', () => {
  beforeEach(() => {
    vi.resetAllMocks(); window.sessionStorage.clear();
    client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    api.advance.mockResolvedValue({ ...progress, current_chapter: 2 });
    api.source.mockResolvedValue({ operation_id: 'operation', previous_source_chapter: 1, source_chapter: 2, view: expanded });
    api.progress.mockResolvedValue({ ...progress, current_chapter: 2 });
    api.savedProgress.mockResolvedValue({ ...progress, current_chapter: 2 });
  });

  it('admits once for the current terminal turn and does not repeat it after expansion or remount', async () => {
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.advanceIfReady(terminalTurn, 5));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    expect(api.source.mock.calls[0]).toEqual(['novel', {
      expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2,
    }, expect.any(String)]);
    await waitFor(() => expect(hook.result.current.isPending).toBe(false));
    hook.unmount();

    const expandedTurn = { ...terminalTurn, ...expanded, player: terminalTurn.player, journal: terminalTurn.journal } as OpenWorldView;
    const reloaded = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: { ...progress, current_chapter: 2 }, routeChapter: 2, navigate: vi.fn() }), { wrapper });
    act(() => reloaded.result.current.advanceIfReady(expandedTurn, 5));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(api.source).toHaveBeenCalledOnce();
  });

  const clocks = [1, 2].flatMap(source => (['saved', 'skipped'] as const).flatMap(status =>
    [false, true].map(legacy => ({ source, status, legacy })),
  ));
  it.each(clocks)('only admits a new $status turn after lock-free remount at source $source (legacy $legacy)', async ({ source, status, legacy }) => {
    const nextSource = source + 1;
    const before = { ...progress, current_chapter: source };
    const after = { ...progress, current_chapter: nextSource };
    const first = {
      ...terminalTurn,
      session: { ...terminalTurn.session, entry_context: { ...terminalTurn.session.entry_context, unlocked_through_chapter: source } },
      journal: [{ ...terminalTurn.journal[0], turn_id: 'a733c562-44d3-4ae0-83b8-33a28c7be35a',
        expected_source_chapter: legacy ? undefined : source, memory_projection_status: status }],
    };
    const admitted = { ...first, session: { ...first.session,
      source_context: { ...first.session.entry_context, unlocked_through_chapter: nextSource } } };
    const next = { ...admitted, session: { ...admitted.session, turn_number: 20 },
      journal: [{ ...first.journal[0], turn_id: 'ed8cbd3f-a179-4108-8525-cb99eec065f9',
        turn_number: 20, expected_source_chapter: nextSource }] };
    api.advance.mockResolvedValue(after);
    api.savedProgress.mockResolvedValueOnce(before).mockResolvedValue(after);
    api.source.mockResolvedValueOnce({ operation_id: 'operation', previous_source_chapter: source,
      source_chapter: nextSource, view: admitted }).mockRejectedValue(new Error('response lost'));
    const navigate = vi.fn();
    const mount = (current: ReadingProgress) => renderHook(
      ({ reading }) => useWorldSourceProgression({ novelId: 'novel', progress: reading, routeChapter: reading.current_chapter, navigate }),
      { wrapper, initialProps: { reading: current } },
    );
    const started = mount(before);
    act(() => started.result.current.advanceIfReady(first, 6));
    await waitFor(() => expect(navigate).toHaveBeenCalledWith(`/reader/novel/${nextSource}#latest-world-narrative`));
    expect(api.source).toHaveBeenCalledExactlyOnceWith('novel', {
      expected_turn_number: 19, expected_source_chapter: source, target_chapter: nextSource,
    }, expect.any(String));
    started.rerender({ reading: after });
    await waitFor(() => expect(started.result.current.locked).toBe(false));
    started.unmount();
    expect(readPendingWorldSource('user', 'novel')).toBeNull();

    const remounted = mount(after);
    expect(remounted.result.current.locked).toBe(false);
    await act(async () => remounted.result.current.advanceIfReady(admitted, 6));
    expect(api.source).toHaveBeenCalledOnce();
    expect(readPendingWorldSource('user', 'novel')).toBeNull();
    await act(async () => remounted.result.current.advanceIfReady(next, 6));
    expect(api.source).toHaveBeenCalledTimes(2);
    expect(api.source.mock.calls[1]).toEqual(['novel', {
      expected_turn_number: 20, expected_source_chapter: nextSource, target_chapter: nextSource + 1,
    }, expect.any(String)]);
    expect(api.source.mock.calls[1][2]).not.toBe(api.source.mock.calls[0][2]);
  });

  it('admits the next terminal turn against its own expected source chapter', async () => {
    const navigate = vi.fn();
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: { ...progress, current_chapter: 2 }, routeChapter: 2, navigate }), { wrapper });
    const next = {
      ...terminalTurn,
      session: { ...terminalTurn.session, turn_number: 20, entry_context: { unlocked_through_chapter: 2 }, source_context: { unlocked_through_chapter: 2 } },
      journal: [{ ...terminalTurn.journal[0], turn_number: 20, expected_source_chapter: 2 }],
    } as OpenWorldView;
    api.advance.mockResolvedValue({ ...progress, current_chapter: 3 });
    api.savedProgress.mockResolvedValue({ ...progress, current_chapter: 3 });
    api.source.mockResolvedValue({ operation_id: 'operation', previous_source_chapter: 2, source_chapter: 3,
      view: { ...next, session: { ...next.session, source_context: { ...next.session.source_context, unlocked_through_chapter: 3 } } } });
    act(() => hook.result.current.advanceIfReady(next, 5));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    expect(api.source.mock.calls[0][1]).toEqual({ expected_turn_number: 20, expected_source_chapter: 2, target_chapter: 3 });
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/reader/novel/3#latest-world-narrative'));
  });

  it.each([
    ['scheduled canonical event', (candidate: OpenWorldView) => ({ ...candidate, session: { ...candidate.session, canonical_events: [{ status: 'scheduled' }] } as OpenWorldView['session'] })],
    ['delayed canonical event', (candidate: OpenWorldView) => ({ ...candidate, session: { ...candidate.session, canonical_events: [{ status: 'delayed' }] } as OpenWorldView['session'] })],
    ['pending projection', (candidate: OpenWorldView) => ({ ...candidate, journal: [{ ...candidate.journal[0], memory_projection_status: 'pending' as const }] })],
    ['recoverable turn', (candidate: OpenWorldView) => ({ ...candidate, recoverable_turn: { turn_id: 'pending', action: { kind: 'travel' as const, target_id: 'gate', intent: 'go' }, expected_turn_number: 19 } })],
    ['initial turn without a journal', (candidate: OpenWorldView) => ({ ...candidate, session: { ...candidate.session, turn_number: 0 }, journal: [] })],
    ['end of book', (candidate: OpenWorldView) => candidate],
    ['route and progress mismatch', (candidate: OpenWorldView) => candidate],
    ['reader progress behind source', (candidate: OpenWorldView) => candidate],
    ['old principal', (candidate: OpenWorldView) => ({ ...candidate, player: { ...candidate.player, user_id: 'old-user' } })],
    ['other novel', (candidate: OpenWorldView) => ({ ...candidate, player: { ...candidate.player, novel_id: 'other-novel' } })],
    ['stored pending turn', (candidate: OpenWorldView) => candidate],
  ])('does not admit for %s', async (reason, mutate) => {
    const currentProgress = progress;
    let routeChapter: number | undefined = 1;
    let candidate = terminalTurn;
    let totalChapters = 5;
    if (reason === 'end of book') totalChapters = 1;
    if (reason === 'route and progress mismatch') routeChapter = 2;
    if (reason === 'reader progress behind source') {
      candidate = {
        ...terminalTurn,
        session: { ...terminalTurn.session, entry_context: { unlocked_through_chapter: 2 }, source_context: { unlocked_through_chapter: 2 } },
        journal: [{ ...terminalTurn.journal[0], expected_source_chapter: 2 }],
      } as OpenWorldView;
    }
    if (reason === 'stored pending turn') window.sessionStorage.setItem(worldTurnPendingStorageKey('user', 'novel'), 'pending');
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: currentProgress, routeChapter, navigate: vi.fn() }), { wrapper });
    act(() => hook.result.current.advanceIfReady(mutate(candidate), totalChapters));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(api.advance, reason).not.toHaveBeenCalled();
    expect(api.source, reason).not.toHaveBeenCalled();
  });

  it('keeps a legacy pending key despite an unconfirmed stored result', async () => {
    const idempotencyKey = 'a733c562-44d3-4ae0-83b8-33a28c7be35a';
    const operation = {
      idempotencyKey,
      request: { expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 },
      result: { operation_id: idempotencyKey, previous_source_chapter: 1, source_chapter: 2 },
      synchronizedChapter: 2,
    };
    storePendingWorldSource('user', 'novel', operation);
    const navigate = vi.fn();
    api.confirm.mockRejectedValue({ isAxiosError: true, response: { status: 404 } });
    const hook = renderHook(() => useWorldSourceProgression({
      novelId: 'novel', progress: { ...progress, current_chapter: 2 }, routeChapter: 2, navigate,
    }), { wrapper });
    await waitFor(() => expect(api.confirm).toHaveBeenCalledWith('novel', idempotencyKey, expect.any(AbortSignal)));
    expect(hook.result.current.locked).toBe(true);
    expect(readPendingWorldSource('user', 'novel')).toEqual(operation);
    expect(api.world).not.toHaveBeenCalled();
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
    expect(navigate).not.toHaveBeenCalled();
  });

  it.each(['old principal', 'other book', 'older source'])('keeps the key if the current-world response has %s', async mismatch => {
    const idempotencyKey = 'a733c562-44d3-4ae0-83b8-33a28c7be35a';
    storePendingWorldSource('user', 'novel', {
      idempotencyKey,
      request: { expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 },
    });
    api.confirm.mockResolvedValue({
      operation_id: idempotencyKey, expected_turn_number: 19, previous_source_chapter: 1, source_chapter: 2,
    });
    api.world.mockResolvedValue({
      ...terminalTurn,
      session: mismatch === 'older source' ? view.session : expanded.session,
      player: { ...terminalTurn.player, user_id: mismatch === 'old principal' ? 'old-user' : 'user' },
      world_state: { user_id: 'user', novel_id: mismatch === 'other book' ? 'other-novel' : 'novel' },
    });
    const navigate = vi.fn();
    const hook = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate }), { wrapper });
    await waitFor(() => expect(hook.result.current.isConfirming).toBe(false));
    expect(api.world).toHaveBeenCalledOnce();
    expect(hook.result.current.locked).toBe(true);
    expect(readPendingWorldSource('user', 'novel')?.idempotencyKey).toBe(idempotencyKey);
    expect(client.getQueryData(['narrative', 'novel', 'open-world'])).toBeUndefined();
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
    expect(navigate).not.toHaveBeenCalled();
  });

  it('keeps a neutral entry locked when saved progress rewinds during confirmation', async () => {
    const idempotencyKey = 'a733c562-44d3-4ae0-83b8-33a28c7be35a';
    storePendingWorldSource('user', 'novel', {
      idempotencyKey,
      request: { expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 },
    });
    api.confirm.mockResolvedValue({
      operation_id: idempotencyKey, expected_turn_number: 19, previous_source_chapter: 1, source_chapter: 2,
    });
    api.world.mockResolvedValue({
      ...terminalTurn, session: expanded.session,
      world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' },
    });
    const navigate = vi.fn();
    const hook = renderHook(() => useWorldSourceProgression({
      novelId: 'novel', progress: { ...progress, current_chapter: 3 }, neutralEntry: true, navigate,
    }), { wrapper });
    await waitFor(() => expect(hook.result.current.isConfirming).toBe(false));
    expect(api.savedProgress).toHaveBeenCalledWith('novel', expect.any(AbortSignal));
    expect(hook.result.current.locked).toBe(true);
    expect(hook.result.current.pending?.idempotencyKey).toBe(idempotencyKey);
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
    expect(navigate).not.toHaveBeenCalled();
  });

  it.each([false, true].flatMap(manual => [
    { manual, cachedTime: '11:00:00.123100001Z', freshTime: '11:00:00.123100Z', cachedMode: 'self', freshMode: 'self', retain: true },
    { manual, cachedTime: '11:00:00.123100Z', freshTime: '11:00:00.123100001Z', cachedMode: 'self', freshMode: 'self', retain: false },
    { manual, cachedTime: '11:00:00.123Z', freshTime: '11:00:00.123000000Z', cachedMode: 'self', freshMode: 'self', retain: false },
    { manual, cachedTime: '11:00:00Z', freshTime: '11:00:00.000000Z', cachedMode: 'character', freshMode: 'self', retain: true },
    { manual, cachedTime: '11:00:00Z', freshTime: '11:00:00.000000Z', cachedMode: 'character', freshMode: 'character', retain: false },
    { manual, cachedTime: '11:59:59.999999999Z', freshTime: '12:00:00Z', cachedMode: 'self', freshMode: 'self', retain: false },
  ] as const))(
    'orders receipt progress (manual=$manual, cached=$cachedTime/$cachedMode, fresh=$freshTime/$freshMode)',
    async ({ manual, cachedTime, freshTime, cachedMode, freshMode, retain }) => {
      const { idempotencyKey, request } = awaitingTurnSource();
      const result = { operation_id: idempotencyKey, previous_source_chapter: 1, source_chapter: 2 };
      storePendingWorldSource('user', 'novel', { idempotencyKey, request, result });
      api.confirm.mockResolvedValue({ ...result, expected_turn_number: 19 });
      api.world.mockResolvedValue(expanded);
      const savedRead = deferred();
      api.savedProgress.mockReturnValue(savedRead.promise);
      const navigate = vi.fn();
      const hook = renderHook(() => useWorldSourceProgression({
        novelId: 'novel', progress: { ...progress, current_chapter: 2 }, routeChapter: manual ? 2 : 1, navigate,
      }), { wrapper });
      try {
        if (manual) {
          expect(api.confirm).not.toHaveBeenCalled();
          await act(async () => hook.result.current.recover());
        }
        await waitFor(() => expect(api.savedProgress).toHaveBeenCalledOnce());
        const key = ['reading-progress', 'novel'];
        const cached = { ...progress, last_read_at: `2026-11-29T${cachedTime}`,
          reader_identity_type: cachedMode };
        const fresh = { ...progress, current_chapter: 2,
          last_read_at: `2026-11-29T${freshTime}`, reader_identity_type: freshMode };
        if (manual) {
          const cancel = client.cancelQueries.bind(client);
          vi.spyOn(client, 'cancelQueries').mockImplementation(async filters => {
            await cancel(filters);
            if (filters?.queryKey?.[0] === key[0]) client.setQueryData(key, cached);
          });
        } else {
          client.setQueryData(key, cached);
        }
        await act(async () => savedRead.resolve(fresh));
        await waitFor(() => expect(hook.result.current.isConfirming).toBe(false));
        expect.soft(client.getQueryData(key)).toEqual(retain ? cached : fresh);
        if (retain || freshMode === 'character') {
          expect(navigate).not.toHaveBeenCalled();
          expect(readPendingWorldSource('user', 'novel')).toMatchObject({ idempotencyKey, request, result });
        } else {
          expect(navigate).toHaveBeenCalledExactlyOnceWith('/reader/novel/2#latest-world-narrative');
        }
        expect(api.source).not.toHaveBeenCalled();
      } finally {
        hook.unmount();
        vi.mocked(client.cancelQueries).mockRestore?.();
        client.clear();
      }
    },
  );

  it('cancels a stale bootstrap read before releasing the source lock', async () => {
    const idempotencyKey = 'a733c562-44d3-4ae0-83b8-33a28c7be35a';
    storePendingWorldSource('user', 'novel', {
      idempotencyKey,
      request: { expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 },
    });
    api.confirm.mockResolvedValue({
      operation_id: idempotencyKey, expected_turn_number: 19, previous_source_chapter: 1, source_chapter: 2,
    });
    api.world.mockResolvedValue({
      ...terminalTurn, session: expanded.session,
      world_state: { user_id: 'user', novel_id: 'novel', updated_at: '2026-11-29T11:00:00Z' },
    });
    const newest = { ...progress, current_chapter: 3, last_read_at: '2026-11-29T11:00:00Z' };
    api.savedProgress.mockResolvedValue(newest);
    const stale = deferred();
    const progressKey = ['reading-progress', 'novel'];
    client.setQueryData(progressKey, progress);
    const staleRead = client.fetchQuery({ queryKey: progressKey, queryFn: () => stale.promise }).catch(() => undefined);
    const navigate = vi.fn();
    renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate }), { wrapper });
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/reader/novel/3#latest-world-narrative'));
    stale.resolve(progress);
    await staleRead;
    expect(client.getQueryData(progressKey)).toEqual(newest);
    expect(api.advance).not.toHaveBeenCalled();
    expect(api.source).not.toHaveBeenCalled();
  });

  it('uses the immutable entry source for legacy turns without chaining after extension', async () => {
    const legacy = {
      ...terminalTurn,
      journal: [{ ...terminalTurn.journal[0], expected_source_chapter: null }],
    } as OpenWorldView;
    const first = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress, routeChapter: 1, navigate: vi.fn() }), { wrapper });
    act(() => first.result.current.advanceIfReady(legacy, 5));
    await waitFor(() => expect(api.source).toHaveBeenCalledOnce());
    first.unmount();

    const extended = {
      ...legacy,
      session: { ...legacy.session, source_context: { unlocked_through_chapter: 2 } },
    } as OpenWorldView;
    const next = renderHook(() => useWorldSourceProgression({ novelId: 'novel', progress: { ...progress, current_chapter: 2 }, routeChapter: 2, navigate: vi.fn() }), { wrapper });
    act(() => next.result.current.advanceIfReady(extended, 5));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(api.source).toHaveBeenCalledOnce();
  });
});

// Retain Chinese journey assertions; English defaults have separate coverage.
beforeLocaleTest(() => setLocale('zh-CN'));

const confirmationWaits = ['receipt', 'world', 'progress', 'cancellation'] as const;
type ConfirmationWait = typeof confirmationWaits[number];
const confirmationHandoffs = ['route', 'identity', 'principal', 'novel', 'operation'] as const;

type ReceiptSchedule =
  | { name: string; wait: ConfirmationWait; handoff: typeof confirmationHandoffs[number]; oldLast: boolean; outcome?: never }
  | { name: string; outcome: 'success' | 'rewind' | 'retry'; handoff?: never };

const receiptSchedules: ReceiptSchedule[] = [
  ...confirmationWaits.flatMap((wait, waitIndex) => confirmationHandoffs.map((handoff, handoffIndex) => ({
    name: `${wait} → ${handoff}`, wait, handoff, oldLast: (waitIndex + handoffIndex) % 2 === 0,
  }))),
  { name: 'current scope succeeds', outcome: 'success' },
  { name: 'saved progress rewinds', outcome: 'rewind' },
  { name: 'transient receipt failure retries', outcome: 'retry' },
];

describe('committed reader receipt schedules', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    window.sessionStorage.clear();
    client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  });

  it.each(receiptSchedules)('$name', async schedule => {
    type Reader = { user: string; novel: string };
    type Cache = { progress: ReadingProgress; world: OpenWorldView };
    const owners = {
      old: { user: 'user', novel: 'novel' },
      next: { user: schedule.handoff === 'principal' ? 'other-user' : 'user',
        novel: schedule.handoff === 'novel' ? 'other-novel' : 'novel' },
      foreign: { user: 'foreign-user', novel: 'foreign-novel' },
    };
    const scope = (owner: Reader) => JSON.stringify([owner.user, owner.novel]);
    const receiptKey = (owner: Reader, key: string) => JSON.stringify([owner.user, owner.novel, key]);
    const cacheFor = (owner: Reader, chapter: number, time: string): Cache => ({
      progress: { ...progress, user_id: owner.user, novel_id: owner.novel, current_chapter: chapter, last_read_at: time },
      world: { ...terminalTurn,
        session: { ...expanded.session, source_context: { ...expanded.session.entry_context, unlocked_through_chapter: chapter } },
        player: { ...terminalTurn.player, user_id: owner.user, novel_id: owner.novel },
        world_state: { user_id: owner.user, novel_id: owner.novel, updated_at: time } as OpenWorldView['world_state'],
      },
    });
    const leg = (owner: Reader, from: number, idempotencyKey: string, epoch: number) => ({
      owner, from, epoch,
      operation: { idempotencyKey, request: {
        expected_turn_number: 19, expected_source_chapter: from, target_chapter: from + 1,
      } } satisfies PendingWorldSource,
      cache: cacheFor(owner, from + 1, `2026-11-29T11:00:0${epoch}Z`),
      gates: { receipt: deferred(), world: deferred(), progress: deferred(), cancellation: deferred() },
      started: [] as ConfirmationWait[],
      cancellations: [] as unknown[],
      signal: undefined as AbortSignal | undefined,
    });
    const old = leg(owners.old, 1, 'a733c562-44d3-4ae0-83b8-33a28c7be35a', 0);
    const next = leg(owners.next, 2, 'b733c562-44d3-4ae0-83b8-33a28c7be35a', 1);
    const foreign = leg(owners.foreign, 1, 'c733c562-44d3-4ae0-83b8-33a28c7be35a', 2);
    if (schedule.outcome === 'rewind') old.cache.progress.current_chapter = old.from;

    // Server records exist before mounting, as after a committed POST with a lost response.
    const receipts = new Map([old, next].map(request => [
      receiptKey(request.owner, request.operation.idempotencyKey), {
        request, response: {
          operation_id: request.operation.idempotencyKey, expected_turn_number: 19,
          previous_source_chapter: request.from, source_chapter: request.from + 1,
        } satisfies WorldSourceConfirmation,
      },
    ]));
    const saved = new Map([old, next].map(request => [scope(request.owner), request]));
    saved.set(scope(old.owner), old);
    let active = old;
    let epoch = old.epoch;
    api.confirm.mockImplementation((novel: string, key: string, signal: AbortSignal) => {
      const match = receipts.get(receiptKey({ user: active.owner.user, novel }, key));
      if (!match) throw new Error('receipt requested outside its owner scope');
      match.request.signal = signal;
      match.request.started.push('receipt');
      return match.request.gates.receipt.promise; // Transport deliberately ignores abort.
    });
    for (const [mock, wait] of [[api.world, 'world'], [api.savedProgress, 'progress']] as const) {
      mock.mockImplementation((novel: string, signal: AbortSignal) => {
        const request = saved.get(scope({ user: active.owner.user, novel }));
        if (!request || request.signal !== signal) throw new Error('read requested outside its confirmation');
        request.started.push(wait);
        return request.gates[wait].promise;
      });
    }
    const originalCancel = client.cancelQueries.bind(client);
    vi.spyOn(client, 'cancelQueries').mockImplementation(async (filter, options) => {
      const waiting = active;
      waiting.cancellations.push(filter);
      if (waiting.cancellations.length === 1) waiting.started.push('cancellation');
      await Promise.all([originalCancel(filter, options), waiting.gates.cancellation.promise]);
    });

    const cacheKeys = (novel: string) => [
      ['reading-progress', novel], ['narrative', novel, 'open-world'], ['narrative', novel, 'world-state'],
    ];
    const expectedCaches = new Map<string, Cache>();
    const expectedPending = new Map<string, { owner: Reader; operation: PendingWorldSource }>();
    const expectedRoutes: string[][] = [];
    const navigate = vi.fn();
    const seedCache = (request: typeof old) => {
      const initial = cacheFor(request.owner, request.from, '2026-11-28T10:00:00Z');
      expectedCaches.set(request.owner.novel, initial);
      const keys = cacheKeys(request.owner.novel);
      [initial.progress, initial.world, initial.world.world_state].forEach((value, i) => client.setQueryData(keys[i], value));
    };
    const seedPending = (request: typeof old) => {
      expectedPending.set(scope(request.owner), { owner: request.owner, operation: request.operation });
      storePendingWorldSource(request.owner.user, request.owner.novel, request.operation);
    };
    for (const request of [foreign, ...(next.owner.novel !== old.owner.novel ? [next] : []), old]) seedCache(request);
    for (const request of [foreign, ...(scope(next.owner) !== scope(old.owner) ? [next] : []), old]) seedPending(request);
    const assertState = () => {
      expect(navigate.mock.calls).toEqual(expectedRoutes);
      for (const [novel, cached] of expectedCaches) {
        expect(cacheKeys(novel).map(key => client.getQueryData(key))).toEqual([
          cached.progress, cached.world, cached.world.world_state,
        ]);
      }
      for (const { owner, operation } of expectedPending.values()) {
        expect(readPendingWorldSource(owner.user, owner.novel)).toEqual(operation);
      }
      for (const [mock, wait] of [[api.confirm, 'receipt'], [api.world, 'world'], [api.savedProgress, 'progress']] as const) {
        expect(mock).toHaveBeenCalledTimes([...old.started, ...next.started].filter(read => read === wait).length);
      }
      // The ordinary progress endpoint may initialize a row.
      expect(api.progress).not.toHaveBeenCalled();
      expect(api.advance).not.toHaveBeenCalled();
      expect(api.source).not.toHaveBeenCalled();
    };

    const props = (request: typeof old, chapter = request.from, identity: ReadingProgress['reader_identity_type'] = 'self') => ({
      novelId: request.owner.novel, userId: request.owner.user, routeChapter: chapter, routeKey: String(epoch), navigate,
      progress: { ...request.cache.progress, current_chapter: chapter, reader_identity_type: identity },
    });
    const mount = (initialProps: ReturnType<typeof props>) => renderHook(useWorldSourceProgression, { initialProps, wrapper });
    if (schedule.outcome === 'retry') vi.useFakeTimers();
    let hook = mount(props(old));
    try {
      assertState();
      const settle = async (request: typeof old, wait: ConfirmationWait) => {
        expect(request.started).toContain(wait);
        const { owner, operation, cache } = request;
        const receipt = receipts.get(receiptKey(owner, operation.idempotencyKey))!.response;
        const response = { receipt, world: cache.world, progress: cache.progress, cancellation: undefined }[wait];
        if (request.epoch === epoch) {
          const pending = expectedPending.get(scope(owner))!;
          if (wait === 'receipt') {
            pending.operation = { ...operation, result: {
              operation_id: operation.idempotencyKey, previous_source_chapter: request.from,
              source_chapter: request.from + 1,
            } };
          }
          if (wait === 'cancellation') {
            if (schedule.outcome === 'rewind') {
              expectedCaches.set(owner.novel, { ...expectedCaches.get(owner.novel)!, progress: cache.progress });
            } else {
              expectedCaches.set(owner.novel, cache);
              pending.operation = { ...pending.operation, synchronizedChapter: cache.progress.current_chapter };
              expectedRoutes.push([`/reader/${owner.novel}/${cache.progress.current_chapter}#latest-world-narrative`]);
            }
          }
        }
        await act(async () => request.gates[wait].resolve(response));
        assertState();
      };
      const finish = async (request: typeof old) => {
        for (const wait of confirmationWaits) await settle(request, wait);
        expect(request.cancellations).toEqual(cacheKeys(request.owner.novel).map(queryKey => ({ queryKey, exact: true })));
      };

      if (!schedule.handoff) {
        if (schedule.outcome === 'retry') {
          const lost = old.gates.receipt;
          old.gates.receipt = deferred();
          await act(async () => lost.reject({ isAxiosError: true, response: { status: 503 } }));
          expect(old.started).toEqual(['receipt']);
          assertState();
          await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
          expect(old.started).toEqual(['receipt', 'receipt']);
        }
        await finish(old);
        expect(hook.result.current.locked).toBe(true);
        return;
      }

      const cut = confirmationWaits.indexOf(schedule.wait);
      for (const wait of confirmationWaits.slice(0, cut)) await settle(old, wait);
      epoch = next.epoch;
      const startsNext = schedule.handoff !== 'route' && schedule.handoff !== 'identity';
      if (startsNext) {
        active = next;
        saved.set(scope(next.owner), next);
        seedCache(next);
        if (schedule.handoff === 'operation') {
          hook.unmount();
          seedPending(next);
          hook = mount(props(next));
        } else {
          hook.rerender(props(next));
        }
      } else {
        const identity = schedule.handoff === 'identity' ? 'character' : 'self';
        hook.rerender(props(old, schedule.handoff === 'route' ? 3 : old.from, identity));
      }
      expect(old.signal?.aborted).toBe(true);
      assertState();
      if (startsNext && schedule.oldLast) await finish(next);
      await settle(old, schedule.wait);
      expect(old.started).toEqual(confirmationWaits.slice(0, cut + 1));
      if (startsNext && !schedule.oldLast) await finish(next);
    } finally {
      hook.unmount();
      vi.useRealTimers();
    }
  });
});
