import { beforeEach as beforeLocaleTest } from 'vitest';
import { setLocale } from '@/shared/lib/i18n';

// Preserve the Chinese sample journeys; English defaults have separate coverage.
beforeLocaleTest(() => setLocale('zh-CN'));
import React, { type PropsWithChildren } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { AxiosError, AxiosHeaders } from 'axios';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { apiClient } from '@/shared/api/client';
import { worldTurnRecoveryIntervalMs } from '@/shared/lib/worldTurnStorage';
import {
  advanceWorldSource,
  isNarrativeChoiceConflict,
  isWorldTurnOutcomeUnknown,
  narrativeKeys,
  useGenerateGameRules,
  useCreatePlayerEntity,
  useEffectiveChapter,
  useNarrativeNode,
  useOpenWorld,
  useStartOpenWorld,
  useSubmitNarrativeChoice,
  useSubmitWorldTurn,
  useWorldTurnConfirmation,
} from './api';

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(settle => {
    resolve = settle;
  });
  return { promise, resolve };
}

function axiosError(status?: number, code?: string) {
  const headers = new AxiosHeaders();
  const config = { headers };
  return new AxiosError('Request failed', undefined, config, undefined, status === undefined
    ? undefined
    : { status, statusText: String(status), config, headers, data: { error: { code } } });
}

const worldTurnRequest = {
  action: { kind: 'travel' as const, target_id: 'gate', intent: '前往城门' },
  idempotencyKey: '80470e95-87cf-4c50-a05c-f7743c43c079',
  expectedTurnNumber: 1,
};
const worldTurnResult = {
  turn_id: worldTurnRequest.idempotencyKey,
  world_state: {
    user_id: 'user',
    novel_id: 'novel',
    updated_at: '2026-08-13T00:00:00Z',
    state: { choices: [], world_events: [] },
  },
};

const terminalWorldTurnResult = {
  ...worldTurnResult,
  memory_projection_status: 'saved' as const,
};

function worldTurnView(turnNumber: number, userId = 'user', novelId = 'novel') {
  return {
    player: { user_id: userId, novel_id: novelId },
    session: { turn_number: turnNumber },
    world_state: { ...worldTurnResult.world_state, user_id: userId, novel_id: novelId },
    journal: [],
  };
}

const queryClient = new QueryClient({
  defaultOptions: {
    mutations: { retry: false },
    queries: { retry: false },
  },
});

function wrapper({ children }: PropsWithChildren) {
  return React.createElement(QueryClientProvider, { client: queryClient }, children);
}

describe('narrative error recovery', () => {
  beforeEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    queryClient.clear();
  });

  it('sends the exact source command with the original idempotency key', async () => {
    const command = { expected_turn_number: 19, expected_source_chapter: 1, target_chapter: 2 };
    const post = vi.spyOn(apiClient, 'post').mockResolvedValue({ data: { source_chapter: 2 } });
    await advanceWorldSource('novel', command, worldTurnRequest.idempotencyKey);
    expect(post).toHaveBeenCalledWith('/narrative/novel/world/source', command, {
      headers: { 'Idempotency-Key': worldTurnRequest.idempotencyKey }, timeout: 30_000,
    });
  });

  it('recognizes the typed choice conflict envelope', () => {
    expect(isNarrativeChoiceConflict(axiosError(409, 'choice_conflict'))).toBe(true);
    expect(isNarrativeChoiceConflict(axiosError(409, 'conflict'))).toBe(false);
  });

  it('keeps the idempotency key only while the world-turn outcome is unknown', () => {
    expect(isWorldTurnOutcomeUnknown(new Error('frontend bug'))).toBe(false);
    expect(isWorldTurnOutcomeUnknown(axiosError())).toBe(true);
    expect(isWorldTurnOutcomeUnknown(axiosError(409, 'turn_in_progress'))).toBe(true);
    expect(isWorldTurnOutcomeUnknown(axiosError(409, 'turn_outcome_unknown'))).toBe(true);
    expect(isWorldTurnOutcomeUnknown(axiosError(409, 'reading_progress_behind_world'))).toBe(true);
    expect(isWorldTurnOutcomeUnknown(axiosError(502, 'llm_error'))).toBe(true);
    expect(isWorldTurnOutcomeUnknown(axiosError(422, 'validation_error'))).toBe(false);
    expect(isWorldTurnOutcomeUnknown(axiosError(409, 'conflict'))).toBe(false);
  });

  it('confirms a failed turn with reads and refreshes the owned world without generation', async () => {
    const world = { player: { user_id: 'user', novel_id: 'novel' }, session: { turn_number: 1 }, world_state: worldTurnResult.world_state };
    queryClient.setQueryData(narrativeKeys.openWorld('novel'), world);
    const post = vi.spyOn(apiClient, 'post');
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: { turn_id: worldTurnRequest.idempotencyKey, status: 'failed' } })
      .mockResolvedValueOnce({ data: world });
    const { result } = renderHook(() => useWorldTurnConfirmation('novel', 'user', worldTurnRequest.idempotencyKey, true), { wrapper });
    await waitFor(() => expect(result.current.data?.refreshedWorld).toEqual(world));
    expect(get).toHaveBeenCalledTimes(2);
    expect(get).toHaveBeenNthCalledWith(1, `/narrative/novel/world/turns/${worldTurnRequest.idempotencyKey}`, { signal: expect.any(AbortSignal), timeout: 5_000 });
    expect(post).not.toHaveBeenCalled();
  });

  it.each([
    { order: 'foreground first', replacement: false, snapshot: 'new active' },
    { order: 'foreground first', replacement: true, snapshot: 'new active' },
    { order: 'confirmation first', replacement: false, snapshot: 'new active' },
    { order: 'confirmation first', replacement: true, snapshot: 'new active' },
    { order: 'foreground first', replacement: false, snapshot: 'same active' },
    { order: 'foreground first', replacement: false, snapshot: 'same idle' },
  ])('resolves $order, replacement=$replacement, snapshot=$snapshot', async ({ order, replacement, snapshot }) => {
    vi.useFakeTimers();
    const key = narrativeKeys.openWorld('novel');
    const before = worldTurnView(1);
    const turnId = worldTurnRequest.idempotencyKey;
    const activeId = replacement ? 'ed3f5292-9492-4537-afcf-468657f1d8c7' : turnId;
    const repeatedIdle = snapshot === 'same idle';
    const current = repeatedIdle ? worldTurnView(1) : {
      ...before,
      recoverable_turn: { turn_id: activeId, action: worldTurnRequest.action, expected_turn_number: 1 },
    };
    const terminal = worldTurnView(2);
    const initiallyCached = queryClient.setQueryData(key, snapshot === 'same active' ? structuredClone(current) : before);
    const confirmationWorld = deferred<{ data: typeof before }>();
    const foregroundWorld = deferred<{ data: typeof current }>();
    const failure = { turn_id: turnId, status: 'failed' };
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: failure })
      .mockReturnValueOnce(confirmationWorld.promise)
      .mockReturnValueOnce(foregroundWorld.promise);
    if (repeatedIdle) get.mockResolvedValueOnce({ data: structuredClone(current) });
    get.mockResolvedValueOnce({ data: { turn_id: activeId, status: 'completed', memory_projection_status: 'saved' } })
      .mockResolvedValueOnce({ data: terminal });
    const post = vi.spyOn(apiClient, 'post');
    const { result, rerender } = renderHook(({ pendingId }) => ({
      check: useWorldTurnConfirmation('novel', 'user', pendingId, true),
      foreground: useOpenWorld('novel', 'user', false),
    }), { wrapper, initialProps: { pendingId: turnId } });
    const tick = async (ms: number) => {
      await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
    };
    await tick(1);
    expect(get).toHaveBeenCalledTimes(2);
    act(() => { void result.current.foreground.refetch(); });
    expect(get).toHaveBeenCalledTimes(3);

    if (order === 'foreground first') {
      foregroundWorld.resolve({ data: current });
      await tick(1);
      expect(queryClient.getQueryData(key)).toEqual(current);
      if (repeatedIdle) {
        act(() => { void result.current.foreground.refetch(); });
        await tick(1);
      }
      if (snapshot !== 'new active') {
        expect(current).not.toBe(initiallyCached);
        expect(queryClient.getQueryData(key)).toBe(initiallyCached);
      }
      confirmationWorld.resolve({ data: before });
      await tick(1);
      expect(result.current.check.data).toEqual(repeatedIdle
        ? { confirmation: failure, refreshedWorld: before }
        : { confirmation: failure });
    } else {
      confirmationWorld.resolve({ data: before });
      await tick(1);
      expect(result.current.check.data?.refreshedWorld).toEqual(before);
      foregroundWorld.resolve({ data: current });
      await tick(1);
    }
    expect(queryClient.getQueryData(key)).toEqual(current);
    expect(get).toHaveBeenCalledTimes(repeatedIdle ? 4 : 3);
    expect(post).not.toHaveBeenCalled();

    if (replacement) rerender({ pendingId: activeId });
    await tick(replacement ? 1 : worldTurnRecoveryIntervalMs + 1);
    expect(get.mock.calls.map(([url]) => url)).toEqual([
      `/narrative/novel/world/turns/${turnId}`,
      '/narrative/novel/world',
      '/narrative/novel/world',
      ...(repeatedIdle ? ['/narrative/novel/world'] : []),
      `/narrative/novel/world/turns/${activeId}`,
      '/narrative/novel/world',
    ]);
    expect(queryClient.getQueryData(key)).toEqual(terminal);
    expect(result.current.check.data?.refreshedWorld).toEqual(terminal);
    expect(post).not.toHaveBeenCalled();
  });

  it.each(['turn', 'source', 'newer', 'active', 'projection', 'equal', 'other timeline', 'other reader', 'receipt source'] as const)(
    'publishes a late foreground world by timeline revision: %s', async scenario => {
      const timeline = (turn: number, entry: number, source?: number, id = 'player') => {
        const view = worldTurnView(turn);
        return {
          ...view, player: { ...view.player, id },
          session: { ...view.session, entry_context: { unlocked_through_chapter: entry },
            source_context: source === undefined ? undefined : { unlocked_through_chapter: source } },
        };
      };
      const turnId = worldTurnRequest.idempotencyKey;
      const settled = timeline(2, 1, 2);
      const late = scenario === 'turn' ? timeline(1, 1, 2)
        : scenario === 'source' ? timeline(2, 1)
        : scenario === 'newer' ? timeline(3, 1, 3)
        : scenario === 'other reader' ? timeline(1, 1)
        : scenario === 'other timeline' ? timeline(1, 1, undefined, 'replacement')
        : scenario === 'active' ? { ...settled, recoverable_turn: { turn_id: turnId,
          action: worldTurnRequest.action, expected_turn_number: 2 } }
        : scenario === 'projection' ? { ...settled, journal: [{ turn_id: turnId, memory_projection_status: 'pending' }] }
        : structuredClone(settled);
      const foreground = deferred<{ data: typeof late }>();
      const get = vi.spyOn(apiClient, 'get')
        .mockResolvedValueOnce({ data: scenario === 'receipt source' ? settled : timeline(1, 1) })
        .mockReturnValueOnce(foreground.promise)
        .mockResolvedValueOnce({ data: { turn_id: turnId, status: 'failed' } })
        .mockResolvedValueOnce({ data: scenario === 'receipt source' ? timeline(2, 1) : settled });
      const post = vi.spyOn(apiClient, 'post');
      const hook = renderHook(({ confirming }) => {
        const world = useOpenWorld('novel', 'user');
        const receipt = useWorldTurnConfirmation('novel', 'user', turnId, confirming);
        return { world, visible: world.data, receipt };
      }, { wrapper, initialProps: { confirming: false } });
      const key = narrativeKeys.openWorld('novel');
      await waitFor(() => expect(hook.result.current.world.isSuccess).toBe(true));
      let refetch!: Promise<unknown>;
      act(() => { refetch = hook.result.current.world.refetch(); });
      await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
      hook.rerender({ confirming: true });
      await waitFor(() => expect(hook.result.current.receipt.isSuccess).toBe(true));
      expect(hook.result.current.receipt.data?.refreshedWorld).toEqual(scenario === 'receipt source' ? undefined : settled);
      const published = queryClient.getQueryData(key);
      expect(published).toEqual(settled);
      if (scenario === 'other reader') {
        queryClient.setQueryData(key, {
          ...settled, player: { ...settled.player, user_id: 'other' },
          world_state: { ...settled.world_state, user_id: 'other' },
        });
      }
      await act(async () => { foreground.resolve({ data: late }); await refetch; });
      const expected = scenario === 'turn' || scenario === 'source' || scenario === 'equal' ? published : late;
      expect(queryClient.getQueryData(key)).toEqual(expected);
      await waitFor(() => expect(hook.result.current.visible).toEqual(queryClient.getQueryData(key)));
      if (expected === published) expect(queryClient.getQueryData(key)).toBe(published);
      expect(get).toHaveBeenCalledTimes(4);
      expect(post).not.toHaveBeenCalled();
    },
  );

  it.each([
    { status: 'in_progress' },
    { status: 'completed', memory_projection_status: 'pending' },
  ])('keeps $status confirmation read-only while unresolved', async status => {
    const post = vi.spyOn(apiClient, 'post');
    const get = vi.spyOn(apiClient, 'get').mockResolvedValue({ data: { turn_id: worldTurnRequest.idempotencyKey, ...status } });
    const { result } = renderHook(() => useWorldTurnConfirmation('novel', 'user', worldTurnRequest.idempotencyKey, true), { wrapper });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.data?.refreshedWorld).toBeUndefined();
    expect(get).toHaveBeenCalledOnce();
    expect(post).not.toHaveBeenCalled();
  });

  it.each(['error', 'older turn', 'older timestamp'] as const)('retains durable failure metadata after a refresh with %s', async mode => {
    const key = narrativeKeys.openWorld('novel');
    const before = worldTurnView(2);
    queryClient.setQueryData(key, before);
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: { turn_id: worldTurnRequest.idempotencyKey, status: 'failed' } });
    if (mode === 'error') {
      get.mockRejectedValueOnce(axiosError(503));
    } else {
      const stale = mode === 'older turn' ? worldTurnView(1) : {
        ...before, world_state: { ...before.world_state, updated_at: '2026-08-12T23:59:59Z' },
      };
      get.mockResolvedValueOnce({ data: stale });
    }
    const post = vi.spyOn(apiClient, 'post');
    const { result } = renderHook(() => useWorldTurnConfirmation('novel', 'user', worldTurnRequest.idempotencyKey, true), { wrapper });
    await waitFor(() => expect(result.current.data?.confirmation.status).toBe('failed'));
    expect(result.current.data?.refreshedWorld).toBeUndefined();
    expect(queryClient.getQueryData(key)).toEqual(before);
    expect(get).toHaveBeenCalledTimes(2);
    expect(post).not.toHaveBeenCalled();
  });

  it('does not replace a new principal cache with a late confirmation refresh', async () => {
    const oldWorld = { player: { user_id: 'user', novel_id: 'novel' }, session: { turn_number: 1 }, world_state: worldTurnResult.world_state };
    const newWorld = { ...oldWorld, player: { user_id: 'other', novel_id: 'novel' } };
    queryClient.setQueryData(narrativeKeys.openWorld('novel'), oldWorld);
    const refresh = deferred<{ data: typeof oldWorld }>();
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: { turn_id: worldTurnRequest.idempotencyKey, status: 'failed' } })
      .mockReturnValueOnce(refresh.promise);
    const { result } = renderHook(() => useWorldTurnConfirmation('novel', 'user', worldTurnRequest.idempotencyKey, true), { wrapper });
    await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
    queryClient.setQueryData(narrativeKeys.openWorld('novel'), newWorld);
    refresh.resolve({ data: oldWorld });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.data?.refreshedWorld).toBeUndefined();
    expect(queryClient.getQueryData(narrativeKeys.openWorld('novel'))).toEqual(newWorld);
  });

  it('keeps a missing turn ambiguous without posting its action', async () => {
    vi.spyOn(apiClient, 'get').mockRejectedValue(axiosError(404));
    const post = vi.spyOn(apiClient, 'post');
    const { result } = renderHook(() => useWorldTurnConfirmation('novel', 'user', worldTurnRequest.idempotencyKey, true), { wrapper });
    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.data).toBeUndefined();
    expect(post).not.toHaveBeenCalled();
  });

  it('does not reuse an effective chapter across reader identities', async () => {
    let resolveCharacter!: (value: { data: {
      chapter_number: number;
      content: string;
      generated: boolean;
    } }) => void;
    const characterResponse = new Promise<{ data: {
      chapter_number: number;
      content: string;
      generated: boolean;
    } }>(resolve => {
      resolveCharacter = resolve;
    });
    vi.spyOn(apiClient, 'get').mockReturnValue(characterResponse as never);
    queryClient.setQueryData(
      narrativeKeys.chapter('novel', 2, 'self', 5),
      { chapter_number: 2, content: 'self-only marker', generated: true },
    );
    const { result, rerender } = renderHook(
      ({ identityScope, progressBoundary }: {
        identityScope: string;
        progressBoundary: number;
      }) => useEffectiveChapter(
        'novel',
        2,
        identityScope,
        progressBoundary,
        true,
      ),
      {
        wrapper,
        initialProps: { identityScope: 'self', progressBoundary: 5 },
      },
    );

    expect(result.current.data?.content).toBe('self-only marker');
    rerender({ identityScope: 'character:character-id', progressBoundary: 5 });
    expect(result.current.data).toBeUndefined();

    resolveCharacter({
      data: { chapter_number: 2, content: 'canon chapter', generated: false },
    });
    await waitFor(() => expect(result.current.data?.content).toBe('canon chapter'));
  });

  it('keeps the branch request alive beyond the bounded server deadline', async () => {
    vi.spyOn(apiClient, 'get').mockResolvedValue({ data: null });

    renderHook(() => useNarrativeNode('novel', 7, true), { wrapper });

    await waitFor(() => {
      expect(apiClient.get).toHaveBeenCalledWith('/narrative/novel/7', {
        timeout: 290_000,
      });
    });
  });

  it('reports an initial 404 as absent when the reader has no pending action', async () => {
    const get = vi.spyOn(apiClient, 'get').mockRejectedValue(axiosError(404));
    const { result } = renderHook(() => useOpenWorld('novel', 'user'), { wrapper });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.data).toBeNull();
    expect(get).toHaveBeenCalledOnce();
  });

  it('does not expose a cached world when the same observer changes principal', async () => {
    const ownedView = worldTurnView(1);
    vi.spyOn(apiClient, 'get').mockResolvedValue({ data: ownedView });
    const { result, rerender } = renderHook(({ userId }) => useOpenWorld('novel', userId), {
      wrapper, initialProps: { userId: 'user' },
    });
    await waitFor(() => expect(result.current.data).toEqual(ownedView));

    rerender({ userId: 'other' });
    expect(result.current.data).toBeUndefined();
  });

  it('keeps the legacy mutation pending until the active view confirms its journal entry', async () => {
    const refreshed = worldTurnView(2);
    const refresh = deferred<{ data: unknown }>();
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: worldTurnView(1) })
      .mockReturnValueOnce(refresh.promise);
    vi.spyOn(apiClient, 'post').mockResolvedValue({ data: worldTurnResult });
    const { result } = renderHook(() => ({
      world: useOpenWorld('novel', 'user'),
      turn: useSubmitWorldTurn('novel', 'user'),
    }), { wrapper });

    await waitFor(() => expect(result.current.world.isSuccess).toBe(true));
    let mutation!: Promise<unknown>;
    act(() => {
      mutation = result.current.turn.mutateAsync(worldTurnRequest);
    });
    await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
    expect(result.current.turn.isPending).toBe(true);

    refresh.resolve({ data: {
      ...refreshed,
      journal: [{ turn_id: worldTurnResult.turn_id, memory_projection_status: 'saved' }],
    } });
    await act(async () => {
      await expect(mutation).resolves.toEqual(worldTurnResult);
    });
  });

  it.each([
    { label: 'the GET returns 404', readError: axiosError(404), view: worldTurnView(1) },
    { label: 'the GET returns 503', readError: axiosError(503), view: worldTurnView(1) },
    { label: 'the view has not reached the committed revision', view: worldTurnView(1) },
    { label: 'the view player belongs to another reader', foreignView: { ...worldTurnView(2), player: { user_id: 'other', novel_id: 'novel' } }, view: worldTurnView(1) },
    { label: 'the view world state belongs to another novel', foreignView: { ...worldTurnView(2), world_state: { ...worldTurnResult.world_state, novel_id: 'other' } }, view: worldTurnView(1) },
    { label: 'the POST returns a different turn key', view: worldTurnView(2), post: { ...terminalWorldTurnResult, turn_id: 'other' } },
    { label: 'the POST returns a different scope', view: worldTurnView(2), post: { ...terminalWorldTurnResult, world_state: { ...worldTurnResult.world_state, user_id: 'other' } } },
  ])('keeps a terminal POST ambiguous when $label', async ({ readError, view, post, foreignView }) => {
    const get = vi.spyOn(apiClient, 'get').mockResolvedValueOnce({ data: worldTurnView(1) });
    if (readError) get.mockRejectedValueOnce(readError);
    else get.mockResolvedValueOnce({ data: foreignView ?? view });
    const submit = vi.spyOn(apiClient, 'post').mockResolvedValueOnce({ data: post ?? terminalWorldTurnResult });
    const { result } = renderHook(() => ({
      world: useOpenWorld('novel', 'user'),
      turn: useSubmitWorldTurn('novel', 'user'),
    }), { wrapper });

    await waitFor(() => expect(result.current.world.isSuccess).toBe(true));
    await act(async () => {
      const error = await result.current.turn.mutateAsync(worldTurnRequest).catch(error => error);
      expect(error.message).toBe('已提交行动尚无法从最新世界状态确认');
      expect(isWorldTurnOutcomeUnknown(error)).toBe(true);
    });
    expect(get).toHaveBeenCalledTimes(2);
    expect(submit).toHaveBeenCalledTimes(1);
    expect(queryClient.getQueryData(narrativeKeys.openWorld('novel'))).toEqual(view);
  });

  it.each([2, 3])('accepts a terminal POST at active revision %i without its journal entry', async turnNumber => {
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: worldTurnView(1) })
      .mockResolvedValueOnce({ data: worldTurnView(turnNumber) });
    const post = vi.spyOn(apiClient, 'post').mockResolvedValueOnce({ data: terminalWorldTurnResult });
    const { result } = renderHook(() => ({
      world: useOpenWorld('novel', 'user'),
      turn: useSubmitWorldTurn('novel', 'user'),
    }), { wrapper });

    await waitFor(() => expect(result.current.world.isSuccess).toBe(true));
    await act(async () => {
      await expect(result.current.turn.mutateAsync(worldTurnRequest)).resolves.toEqual(terminalWorldTurnResult);
    });

    expect(get.mock.calls.map(([path]) => path)).toEqual(['/narrative/novel/world', '/narrative/novel/world']);
    expect(post).toHaveBeenCalledExactlyOnceWith(
      '/narrative/novel/world/turns',
      { ...worldTurnRequest.action, expected_turn_number: 1 },
      expect.objectContaining({ headers: { 'Idempotency-Key': worldTurnRequest.idempotencyKey } }),
    );
    await waitFor(() => expect(result.current.world.data?.session.turn_number).toBe(turnNumber));
  });

  it.each([
    { journal: [], message: '已提交行动尚未出现在最新世界状态中' },
    { journal: [{ turn_id: worldTurnResult.turn_id, memory_projection_status: 'pending' }], message: '已提交行动的记忆投影尚未确认' },
  ])('keeps legacy responses ambiguous without a matching terminal journal entry', async ({ journal, message }) => {
    vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: worldTurnView(1) })
      .mockResolvedValueOnce({ data: { ...worldTurnView(2), journal } });
    vi.spyOn(apiClient, 'post').mockResolvedValueOnce({ data: worldTurnResult });
    const { result } = renderHook(() => ({
      world: useOpenWorld('novel', 'user'),
      turn: useSubmitWorldTurn('novel', 'user'),
    }), { wrapper });

    await waitFor(() => expect(result.current.world.isSuccess).toBe(true));
    await act(async () => {
      const error = await result.current.turn.mutateAsync(worldTurnRequest).catch(error => error);
      expect(error.message).toBe(message);
      expect(isWorldTurnOutcomeUnknown(error)).toBe(true);
    });
  });

  it('keeps the original scope and rejects confirmation if navigation leaves only a cached view', async () => {
    const response = deferred<{ data: unknown }>();
    const get = vi.spyOn(apiClient, 'get')
      .mockResolvedValueOnce({ data: worldTurnView(3) })
      .mockResolvedValueOnce({ data: worldTurnView(5, 'user', 'next') });
    const post = vi.spyOn(apiClient, 'post').mockReturnValueOnce(response.promise);
    const { result, rerender } = renderHook(({ novelId }) => ({
      world: useOpenWorld(novelId, 'user'),
      turn: useSubmitWorldTurn(novelId, 'user'),
    }), { initialProps: { novelId: 'novel' }, wrapper });

    await waitFor(() => expect(result.current.world.data?.session.turn_number).toBe(3));
    let mutation!: Promise<unknown>;
    act(() => {
      mutation = result.current.turn.mutateAsync(worldTurnRequest);
    });
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    rerender({ novelId: 'next' });
    await waitFor(() => expect(result.current.world.data?.player.novel_id).toBe('next'));

    await act(async () => {
      response.resolve({ data: terminalWorldTurnResult });
      expect(isWorldTurnOutcomeUnknown(await mutation.catch(error => error))).toBe(true);
    });
    expect(get.mock.calls.map(([path]) => path)).toEqual(['/narrative/novel/world', '/narrative/next/world']);
    expect(queryClient.getQueryState(narrativeKeys.openWorld('novel'))?.isInvalidated).toBe(true);
    expect(queryClient.getQueryState(narrativeKeys.openWorld('next'))?.isInvalidated).toBe(false);
  });

  it('refreshes the authoritative journal when another turn already owns the slot', async () => {
    const error = axiosError(409, 'turn_in_progress');
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue();
    vi.spyOn(apiClient, 'post').mockRejectedValue(error);
    const { result } = renderHook(() => useSubmitWorldTurn('novel', 'user'), { wrapper });

    await act(async () => {
      await expect(result.current.mutateAsync(worldTurnRequest)).rejects.toBe(error);
    });

    expect(invalidate).toHaveBeenCalledWith({
      queryKey: narrativeKeys.openWorld('novel'),
      refetchType: 'active',
    });
  });

  it('invalidates a stale open-world view after any choice conflict response', async () => {
    const error = axiosError(409, 'conflict');
    vi.spyOn(apiClient, 'post').mockRejectedValue(error);
    queryClient.setQueryData(narrativeKeys.openWorld('novel'), null);

    const { result } = renderHook(
      () => useSubmitNarrativeChoice('novel'),
      { wrapper },
    );

    await act(async () => {
      await expect(result.current.mutateAsync({ nodeId: 'node', choiceIndex: 0 }))
        .rejects.toBe(error);
    });

    await waitFor(() => expect(
      queryClient.getQueryState(narrativeKeys.openWorld('novel'))?.isInvalidated,
    ).toBe(true));
  });

  it('honors Retry-After while polling an in-progress game-rule generation', async () => {
    vi.useFakeTimers();
    const template = {
      novel_id: 'novel',
      canon_model_version: 1,
      schema_version: 1,
      prompt_version: '1.0',
      point_budget: 30,
      minimum_score: 8,
      maximum_score: 15,
      attributes: [],
      action_rules: [],
      source_chapters: [1],
    };
    const inProgress = {
      isAxiosError: true,
      response: {
        status: 409,
        data: { error: { code: 'game_rule_generation_in_progress' } },
        headers: { 'retry-after': '3' },
      },
    };
    const post = vi.spyOn(apiClient, 'post')
      .mockRejectedValueOnce(inProgress)
      .mockResolvedValueOnce({ data: template });
    const { result } = renderHook(
      () => useGenerateGameRules('novel'),
      { wrapper },
    );

    let completion: Promise<unknown>;
    act(() => {
      completion = result.current.mutateAsync();
    });
    await vi.advanceTimersByTimeAsync(2_999);
    expect(post).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);

    await expect(completion!).resolves.toEqual(template);
    expect(post).toHaveBeenCalledTimes(2);
  });

  it('cannot publish a delayed choice response after the principal cache is cleared', async () => {
    const response = deferred<unknown>();
    vi.spyOn(apiClient, 'post').mockReturnValue(response.promise as never);
    const choice = renderHook(() => useSubmitNarrativeChoice('novel'), { wrapper });
    let mutation!: Promise<unknown>;

    act(() => {
      mutation = choice.result.current.mutateAsync({ nodeId: 'node', choiceIndex: 0 });
    });
    await waitFor(() => expect(apiClient.post).toHaveBeenCalledOnce());

    queryClient.clear();
    const currentChapter = {
      chapter_number: 2,
      content: 'principal B canon',
      generated: false,
    };
    vi.spyOn(apiClient, 'get').mockResolvedValue({ data: currentChapter } as never);
    const principalB = renderHook(
      () => useEffectiveChapter('novel', 2, 'character:principal-b', 2, true),
      { wrapper },
    );
    await waitFor(() => expect(principalB.result.current.data).toEqual(currentChapter));

    response.resolve({
      data: {
        chapter_number: 2,
        consequence: 'principal A consequence',
        transition: {},
        chapter_content: 'principal A only marker',
        world_state: { user_id: 'principal-a', state: { choices: [] } },
      },
    });
    await act(async () => mutation);

    await waitFor(() => expect(apiClient.get).toHaveBeenCalledTimes(2));
    expect(principalB.result.current.data).toEqual(currentChapter);
    expect(queryClient.getQueryData(narrativeKeys.worldState('novel'))).toBeUndefined();
    expect(queryClient.getQueriesData({ queryKey: ['narrative', 'novel', 'chapter'] }))
      .not.toContainEqual(expect.arrayContaining([
        expect.anything(),
        expect.objectContaining({ content: 'principal A only marker' }),
      ]));
  });

  it('cannot publish a delayed world turn after the principal cache is cleared', async () => {
    const response = deferred<unknown>();
    vi.spyOn(apiClient, 'post').mockReturnValue(response.promise as never);
    const turn = renderHook(({ userId }) => useSubmitWorldTurn('novel', userId), {
      wrapper, initialProps: { userId: 'principal-a' },
    });
    let mutation!: Promise<unknown>;

    act(() => {
      mutation = turn.result.current.mutateAsync(worldTurnRequest);
    });
    await waitFor(() => expect(apiClient.post).toHaveBeenCalledOnce());

    queryClient.clear();
    turn.rerender({ userId: 'principal-b' });
    const currentView = worldTurnView(8, 'principal-b');
    vi.spyOn(apiClient, 'get').mockResolvedValue({ data: currentView } as never);
    const principalB = renderHook(() => useOpenWorld('novel', 'principal-b'), { wrapper });
    await waitFor(() => expect(principalB.result.current.data).toEqual(currentView));

    response.resolve({
      data: {
        ...terminalWorldTurnResult,
        world_state: {
          ...terminalWorldTurnResult.world_state,
          user_id: 'principal-a',
          state: { choices: [], world_events: ['principal A only marker'] },
        },
      },
    });
    await act(async () => {
      expect(isWorldTurnOutcomeUnknown(await mutation.catch(error => error))).toBe(true);
    });

    await waitFor(() => expect(apiClient.get).toHaveBeenCalledTimes(2));
    expect(principalB.result.current.data).toEqual(currentView);
    expect(queryClient.getQueryData(narrativeKeys.worldState('novel'))).toBeUndefined();
  });

  it('does not repopulate player or open-world caches from old principal responses', async () => {
    const playerResponse = deferred<unknown>();
    const worldResponse = deferred<unknown>();
    vi.spyOn(apiClient, 'put').mockReturnValue(playerResponse.promise as never);
    vi.spyOn(apiClient, 'post').mockReturnValue(worldResponse.promise as never);
    const player = renderHook(() => useCreatePlayerEntity('novel'), { wrapper });
    const world = renderHook(() => useStartOpenWorld('novel'), { wrapper });
    let playerMutation!: Promise<unknown>;
    let worldMutation!: Promise<unknown>;

    act(() => {
      playerMutation = player.result.current.mutateAsync({
        checkpoint_chapter: 2,
        name: 'A',
        background: 'A',
        capabilities: [],
        location_id: 'gate',
        inventory: [],
        rules: {
          mode: 'narrative',
          canon_model_version: null,
          template_schema_version: null,
          template_prompt_version: null,
          attributes: {},
        },
      });
      worldMutation = world.result.current.mutateAsync();
    });
    await waitFor(() => {
      expect(apiClient.put).toHaveBeenCalledOnce();
      expect(apiClient.post).toHaveBeenCalledOnce();
    });

    queryClient.clear();
    const playerKey = narrativeKeys.playerEntry('novel', 2);
    const worldKey = narrativeKeys.openWorld('novel');
    const currentPlayer = { player: { name: 'principal B' } };
    const currentWorld = { world_state: { user_id: 'principal-b' } };
    queryClient.setQueryData(playerKey, currentPlayer);
    queryClient.setQueryData(worldKey, currentWorld);

    playerResponse.resolve({ data: { checkpoint_chapter: 2, player: { name: 'principal A' } } });
    worldResponse.resolve({ data: { world_state: { user_id: 'principal-a' } } });
    await act(async () => Promise.all([playerMutation, worldMutation]));

    expect(queryClient.getQueryData(playerKey)).toEqual(currentPlayer);
    expect(queryClient.getQueryData(worldKey)).toEqual(currentWorld);
    expect(queryClient.getQueryData(narrativeKeys.worldState('novel'))).toBeUndefined();
  });
});
