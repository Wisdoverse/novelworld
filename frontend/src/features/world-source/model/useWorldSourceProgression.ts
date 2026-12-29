import { displayMessage, UiMessageError, useLocale, type MessageKey, type UiMessage } from '@/shared/lib/i18n';
import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { isAxiosError } from 'axios';
import { advanceReadingProgress, fetchReadingProgress, fetchSavedReadingProgress, readingProgressKeys } from '@/entities/reading-progress';
import { advanceWorldSource, confirmWorldSource, fetchOpenWorld, isOpenWorldInScope, narrativeKeys } from '@/entities/narrative';
import { getApiErrorCode, getApiErrorMessage } from '@/shared/api/client';
import { effectiveWorldContext } from '@/shared/lib/worldSourceContext';
import { worldTurnPendingStorageKey } from '@/shared/lib/worldTurnStorage';
import { readPendingWorldSource, storePendingWorldSource, type PendingWorldSource } from '@/shared/lib/worldSourceStorage';
import type { OpenWorldView, ReadingProgress } from '@/shared/types';

const confirmationRetryDelaysMs = [1_000, 2_000, 5_000];
const confirmationDeadlineMs = 20_000;

function confirmationRetryDelay(failure: unknown, backoff: number, checkForCommit: boolean) {
  if (!isAxiosError(failure)) return;
  const status = failure.response?.status;
  if (status === 429) {
    const retryAfter = Number(failure.response?.headers?.['retry-after']);
    return Math.max(backoff, Number.isFinite(retryAfter) ? retryAfter * 1_000 : 0);
  }
  if (status === undefined || status === 408 || status >= 500
    || (status === 404 && checkForCommit && getApiErrorCode(failure) === 'not_found')) return backoff;
}

function sourceErrorMessage(failure: unknown, fallback: MessageKey): UiMessage {
  return failure instanceof UiMessageError ? failure.uiMessage
    : getApiErrorMessage(failure, '') || { key: fallback };
}

// Chrono emits UTC seconds with zero, three, six, or nine fractional digits.
function isLaterUtc(candidate: string, reference: string) {
  const utc = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d{3}|\d{6}|\d{9}))?Z$/;
  const left = utc.exec(candidate);
  const right = utc.exec(reference);
  return !!left && !!right && (left[1] > right[1]
    || (left[1] === right[1] && (left[2] ?? '').padEnd(9, '0') > (right[2] ?? '').padEnd(9, '0')));
}

export function useWorldSourceProgression({ novelId, userId, progress, routeChapter, routeKey, neutralEntry = false, navigate }: {
  novelId: string;
  userId?: string;
  progress?: ReadingProgress;
  routeChapter?: number;
  routeKey?: string;
  neutralEntry?: boolean;
  navigate: (path: string) => void;
}) {
  useLocale();
  const queryClient = useQueryClient();
  const ownerId = userId ?? progress?.user_id;
  const scope = `${ownerId}:${novelId}`;
  const [state, setState] = useState<{ scope: string; pending: PendingWorldSource | null }>(() => ({
    scope, pending: readPendingWorldSource(ownerId, novelId),
  }));
  // Resolve storage synchronously before ReaderPage's absolute progress-save effect,
  // including the render where the authenticated progress first becomes available.
  const pending = state.scope === scope ? state.pending : readPendingWorldSource(ownerId, novelId);
  const [status, setStatus] = useState<{ scope: string; pending: boolean; error?: UiMessage }>({ scope, pending: false });
  const isPending = status.scope === scope && status.pending;
  const errorNotice = status.scope === scope ? status.error : undefined;
  const error = displayMessage(errorNotice);
  const setIsPending = (value: boolean) => setStatus(current => ({
    ...(current.scope === scope ? current : { scope }), pending: value,
  }));
  const setError = (message?: UiMessage) => setStatus(current => ({
    ...(current.scope === scope ? current : { scope, pending: false }), error: message,
  }));
  const flight = useRef(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const currentScope = useRef(scope);
  currentScope.current = scope;
  const location = `${routeChapter}:${routeKey ?? ''}`;
  const reader = useRef({ location, identity: progress?.reader_identity_type, pendingKey: pending?.idempotencyKey });
  reader.current = { location, identity: progress?.reader_identity_type, pendingKey: pending?.idempotencyKey };
  const admissionLocation = useRef<{ key: string; location: string } | undefined>(undefined);
  const synchronizedKey = useRef<string | undefined>(undefined);
  const finishFlight = () => {
    flight.current = false;
    // Wake the current book and retire the old book's busy status on navigation.
    // Preserve recovery keys and never publish an old scope's private response.
    if (mounted.current) setStatus(current => ({ ...current, pending: false }));
  };
  const remember = (next: PendingWorldSource | null) => {
    if (!mounted.current || !ownerId || currentScope.current !== scope) return;
    storePendingWorldSource(ownerId, novelId, next);
    setState({ scope, pending: next });
  };
  useEffect(() => {
    if (pending?.notDispatched === true && progress?.reader_identity_type === 'character') {
      // This new automatic source request was never dispatched. Keep
      // character-mode original reading usable without dropping unknown outcomes.
      if (routeChapter !== progress.current_chapter) {
        navigate(`/reader/${novelId}/${progress.current_chapter}`);
        return;
      }
      remember(null);
      return;
    }
    if (pending?.synchronizedChapter && synchronizedKey.current === pending.idempotencyKey
      && progress?.reader_identity_type === 'self'
      && routeChapter !== undefined && routeChapter === progress.current_chapter
      && routeChapter >= pending.synchronizedChapter) remember(null);
  }, [pending, routeChapter, progress?.current_chapter, progress?.reader_identity_type, scope]);

  const hasNewerWorld = (view: OpenWorldView, userId: string) => {
    const cachedState = queryClient.getQueryData<OpenWorldView['world_state']>(narrativeKeys.worldState(novelId));
    const updatedAt = view.world_state.updated_at;
    if (cachedState?.user_id === userId && cachedState.novel_id === novelId
      && isLaterUtc(cachedState.updated_at, updatedAt)) return true;
    const cachedWorld = queryClient.getQueryData<OpenWorldView>(narrativeKeys.openWorld(novelId));
    return isOpenWorldInScope(cachedWorld, userId, novelId)
      && (cachedWorld.session.turn_number > view.session.turn_number
        || effectiveWorldContext(cachedWorld.session).unlocked_through_chapter > effectiveWorldContext(view.session).unlocked_through_chapter
        || isLaterUtc(cachedWorld.world_state.updated_at, updatedAt));
  };

  const progressKey = readingProgressKeys.detail(novelId);
  const cancelSynchronizationReads = () => Promise.all([
    progressKey, narrativeKeys.openWorld(novelId), narrativeKeys.worldState(novelId),
  ].map(queryKey => queryClient.cancelQueries({ queryKey, exact: true })));
  const progressBlocksPublication = (fresh: ReadingProgress) => {
    const cached = queryClient.getQueryData<ReadingProgress>(progressKey);
    return cached?.user_id === fresh.user_id && cached.novel_id === novelId
      && (isLaterUtc(cached.last_read_at, fresh.last_read_at)
        // Identity changes do not advance last_read_at.
        || (cached.reader_identity_type === 'character' && fresh.reader_identity_type === 'self'));
  };

  const publishSynchronization = (operation: PendingWorldSource, view: OpenWorldView, freshProgress: ReadingProgress, admittedChapter: number) => {
    const source = effectiveWorldContext(view.session).unlocked_through_chapter;
    const chapter = Math.max(source, admittedChapter, freshProgress.current_chapter);
    synchronizedKey.current = operation.idempotencyKey;
    remember({ ...operation, synchronizedChapter: chapter });
    queryClient.setQueryData(readingProgressKeys.detail(novelId), freshProgress);
    queryClient.setQueryData(narrativeKeys.openWorld(novelId), view);
    queryClient.setQueryData(narrativeKeys.worldState(novelId), view.world_state);
    navigate(`/reader/${novelId}/${chapter}#latest-world-narrative`);
  };

  const [checkedConfirmation, setCheckedConfirmation] = useState<string>();
  const [requestedConfirmation, setRequestedConfirmation] = useState<string>();
  const originChapter = pending?.originChapter ?? pending?.request.expected_source_chapter;
  const confirmationLocation = pending ? `${scope}:${pending.idempotencyKey}:${location}` : undefined;
  const manualConfirmation = confirmationLocation !== undefined && confirmationLocation === requestedConfirmation;
  // The shelf opens a chapterless route. Confirm there before choosing a chapter.
  const originalLocation = (neutralEntry || routeChapter === originChapter || routeChapter === pending?.synchronizedChapter)
    && (admissionLocation.current?.key !== pending?.idempotencyKey || admissionLocation.current?.location === location);
  const isSynchronizing = Boolean(pending && synchronizedKey.current === pending.idempotencyKey);
  const checkKey = pending && !pending.terminal && !pending.notDispatched && !pending.awaitingTurn
    && !isSynchronizing && progress?.reader_identity_type === 'self' && progress.novel_id === novelId
    && (neutralEntry || routeChapter !== undefined) && (originalLocation || manualConfirmation)
    ? confirmationLocation : undefined;
  const isConfirming = Boolean((checkKey && checkKey !== checkedConfirmation && !isPending)
    || (neutralEntry && isSynchronizing));

  useEffect(() => {
    if (!checkKey || !isConfirming || !pending || !progress || originChapter === undefined) return;
    const operation = pending;
    const userId = progress.user_id;
    const entryChapter = routeChapter ?? progress.current_chapter;
    const controller = new AbortController();
    const { signal } = controller;
    let wake: (() => void) | undefined;
    const abort = () => { controller.abort(); wake?.(); };
    const deadlineAt = Date.now() + confirmationDeadlineMs;
    admissionLocation.current = { key: operation.idempotencyKey, location };
    const isCurrent = () => !signal.aborted && mounted.current && currentScope.current === scope
      && reader.current.location === location && reader.current.identity === 'self'
      && reader.current.pendingKey === operation.idempotencyKey;
    const deadline = window.setTimeout(() => {
      if (isCurrent()) setCheckedConfirmation(checkKey);
      abort();
    }, confirmationDeadlineMs);
    const read = async <Result>(request: () => Promise<Result>, checkForCommit = false) => {
      for (const backoff of confirmationRetryDelaysMs) {
        try {
          return await request();
        } catch (failure) {
          const delay = confirmationRetryDelay(failure, backoff, checkForCommit);
          if (!isCurrent() || delay === undefined || Date.now() + delay >= deadlineAt) throw failure;
          await new Promise<void>(resolve => {
            const timer = window.setTimeout(resolve, delay);
            wake = () => { window.clearTimeout(timer); resolve(); };
          });
          wake = undefined;
          if (!isCurrent()) throw failure;
        }
      }
      return request();
    };
    const check = async () => {
      try {
        const receipt = await read(() => confirmWorldSource(novelId, operation.idempotencyKey, signal), true);
        const { expected_turn_number, expected_source_chapter, target_chapter } = operation.request;
        if (!isCurrent() || receipt?.operation_id !== operation.idempotencyKey
          || receipt.expected_turn_number !== expected_turn_number
          || receipt.previous_source_chapter !== expected_source_chapter || receipt.source_chapter !== target_chapter) return;
        // This hint selects a read-only fallback. Every retry validates the receipt again.
        const confirmed = { ...operation, result: { operation_id: receipt.operation_id,
          previous_source_chapter: receipt.previous_source_chapter, source_chapter: receipt.source_chapter } };
        remember(confirmed);
        const view = await read(() => fetchOpenWorld(novelId, signal));
        if (!isCurrent() || !isOpenWorldInScope(view, userId, novelId)) return;
        const source = effectiveWorldContext(view.session).unlocked_through_chapter;
        if (!Number.isSafeInteger(source) || source < target_chapter
          || !Number.isSafeInteger(view.session.turn_number) || view.session.turn_number < expected_turn_number) return;
        const fresh = await read(() => fetchSavedReadingProgress(novelId, signal));
        if (!isCurrent() || fresh.user_id !== userId || fresh.novel_id !== novelId
          || !Number.isSafeInteger(fresh.current_chapter)) return;
        const progressOnly = fresh.reader_identity_type !== 'self'
          || fresh.current_chapter < Math.max(manualConfirmation ? entryChapter : originChapter, source, entryChapter);
        if (progressBlocksPublication(fresh) || (!progressOnly && hasNewerWorld(view, userId))) return;
        // An older bootstrap read must not replace these snapshots after paging unlocks.
        await cancelSynchronizationReads();
        if (!isCurrent() || progressBlocksPublication(fresh)) return;
        if (progressOnly) {
          queryClient.setQueryData(progressKey, fresh);
          return;
        }
        if (hasNewerWorld(view, userId)) return;
        publishSynchronization(confirmed, view, fresh, receipt.source_chapter);
        setError(undefined);
      } catch {
        // Keep the exact key for explicit recovery after these reads stop.
      } finally {
        window.clearTimeout(deadline);
        if (isCurrent()) setCheckedConfirmation(checkKey);
      }
    };
    void check();
    return () => { window.clearTimeout(deadline); abort(); };
  }, [checkKey, isConfirming]);

  const synchronize = async (operation: PendingWorldSource, view: OpenWorldView, admittedChapter: number, automatic = false) => {
    const isCurrent = () => mounted.current && currentScope.current === scope
      && reader.current.location === location && reader.current.identity === 'self';
    const userId = progress?.user_id;
    if (!isCurrent() || !userId || userId !== ownerId || !isOpenWorldInScope(view, userId, novelId)) return;
    const freshProgress = await fetchSavedReadingProgress(novelId);
    if (!isCurrent()) return;
    if (freshProgress.user_id !== userId || freshProgress.novel_id !== novelId
      || freshProgress.reader_identity_type !== 'self'
      || !Number.isSafeInteger(freshProgress.current_chapter)) throw new UiMessageError({ key: "Your reading identity changed. Reload the page." });
    const source = effectiveWorldContext(view.session).unlocked_through_chapter;
    // A rewind after commit hides source content. Keep the exact key until the
    // reader explicitly restores progress; do not silently undo the rewind.
    if (freshProgress.current_chapter < Math.max(source, automatic ? operation.originChapter ?? source : source)) {
      throw new UiMessageError({ key: "Reading progress is behind the world's current source. Restore progress before confirming." });
    }
    const canPublish = () =>
      isCurrent() && !progressBlocksPublication(freshProgress) && !hasNewerWorld(view, userId);
    if (!canPublish()) return;
    await cancelSynchronizationReads();
    if (!canPublish()) return;
    publishSynchronization(operation, view, freshProgress, admittedChapter);
  };

  const run = async (operation: PendingWorldSource, automatic = false) => {
    if (flight.current || !progress?.user_id) return;
    flight.current = true;
    setIsPending(true);
    setError(undefined);
    const dispatched = { ...operation, notDispatched: undefined, awaitingTurn: undefined };
    remember(dispatched);
    let confirmed = dispatched;
    let sourceRequested = false;
    try {
      const fresh = automatic ? await fetchSavedReadingProgress(novelId) : await fetchReadingProgress(novelId);
      if (!mounted.current || currentScope.current !== scope
        || (automatic && reader.current.location !== location)) return;
      if (fresh.user_id !== progress.user_id || fresh.novel_id !== novelId
        || fresh.reader_identity_type !== 'self' || fresh.current_chapter < operation.request.expected_source_chapter
        || (automatic && fresh.current_chapter < progress.current_chapter)) {
        remember({ ...operation, terminal: automatic, notDispatched: automatic });
        if (fresh.user_id === progress.user_id && fresh.novel_id === novelId) {
          queryClient.setQueryData(readingProgressKeys.detail(novelId), fresh);
        }
        setError({ key: "Your reading identity or progress changed. Automatic continuation paused. Restore the latest state." });
        return;
      }
      // A repeated monotonic unlock is safe after either owner's response is lost.
      // The owner atomically checks this fresh snapshot and self identity so a
      // concurrent rewind or identity switch cannot be overwritten by this call.
      await advanceReadingProgress(novelId, operation.request.target_chapter, fresh.current_chapter);
      if (!mounted.current || currentScope.current !== scope
        || (automatic && reader.current.location !== location)) return;
      sourceRequested = true;
      const result = await advanceWorldSource(novelId, operation.request, operation.idempotencyKey);
      confirmed = { ...dispatched, result: { operation_id: result.operation_id,
        previous_source_chapter: result.previous_source_chapter, source_chapter: result.source_chapter } };
      remember(confirmed);
      await synchronize(confirmed, result.view, result.source_chapter, automatic);
    } catch (failure) {
      if (!mounted.current || currentScope.current !== scope) return;
      const code = getApiErrorCode(failure);
      if (code === 'reading_progress_changed' || code === 'reader_identity_unavailable') {
        // A progress refusal cannot settle an older unknown source outcome.
        const notDispatched = automatic && !sourceRequested;
        remember({ ...confirmed, terminal: notDispatched, notDispatched });
      }
      const terminal = code === 'world_source_changed' || code === 'world_source_order_conflict'
        || code === 'world_source_unavailable' || code === 'invalid_request' || code === 'idempotency_conflict';
      if (terminal) remember({ ...confirmed, terminal: true });
      if (automatic && sourceRequested && !terminal && code !== 'world_source_busy'
        && code !== 'reading_progress_changed' && code !== 'reader_identity_unavailable') return;
      if (code === 'world_source_busy') {
        remember({ ...confirmed, awaitingTurn: true });
        // The unresolved turn can belong to a closed tab. Keep this source key,
        // but recover the server's exact turn instead of waiting forever.
        const isCurrent = () => mounted.current && currentScope.current === scope && reader.current.identity === 'self';
        try {
          const view = await fetchOpenWorld(novelId);
          if (!isCurrent()) return;
          const worldKey = narrativeKeys.openWorld(novelId);
          const worldStateKey = narrativeKeys.worldState(novelId);
          if (ownerId && isOpenWorldInScope(view, ownerId, novelId) && !hasNewerWorld(view, ownerId)) {
            // Disabling a query leaves its in-flight read able to publish.
            await Promise.all([worldKey, worldStateKey].map(queryKey =>
              queryClient.cancelQueries({ queryKey, exact: true }),
            ));
            if (!isCurrent()) return;
            if (!hasNewerWorld(view, ownerId)) {
              queryClient.setQueryData(worldKey, view);
              queryClient.setQueryData(worldStateKey, view.world_state);
            }
          }
        } catch {
          // A failed guarded read keeps both mutations locked; retry can refetch.
        }
        if (!isCurrent()) return;
      }
      setError(code === 'reading_progress_changed' || code === 'reader_identity_unavailable'
        ? { key: "Your reading identity or progress changed. Automatic continuation paused. Restore the latest state." }
        : code === 'world_source_busy'
        ? { key: "The previous action is still being confirmed. The next scene cannot be admitted yet. Retry the original request later." }
        : code === 'world_source_changed'
          ? { key: "Another window changed the world. Restore the latest world before deciding your next move." }
          : code === 'world_source_order_conflict'
            ? { key: "New source events conflict with the existing story order and cannot be admitted yet." }
            : code === 'world_source_unavailable'
              ? { key: "The next chapter has no complete source available yet. Restore the latest world." }
              : sourceErrorMessage(failure, "The next chapter may be unlocked, but world admission is unconfirmed. Continue confirming the original request."));
    } finally {
      finishFlight();
    }
  };
  const start = (view: OpenWorldView, automatic = false) => {
    if (pending || flight.current) return;
    const source = effectiveWorldContext(view.session).unlocked_through_chapter;
    const idempotencyKey = crypto.randomUUID();
    if (automatic) admissionLocation.current = { key: idempotencyKey, location };
    void run({ idempotencyKey, ...(automatic && { originChapter: routeChapter }), request: {
      expected_turn_number: view.session.turn_number,
      expected_source_chapter: source,
      target_chapter: source + 1,
    } }, automatic);
  };
  const advanceIfReady = (view: OpenWorldView, totalChapters: number) => {
    if (!progress || progress.reader_identity_type !== 'self'
      || view.player?.user_id !== progress.user_id || view.player.novel_id !== novelId
      || routeChapter !== progress.current_chapter || pending || flight.current) return;
    const source = effectiveWorldContext(view.session).unlocked_through_chapter;
    const latest = view.journal.find(entry => entry.turn_number === view.session.turn_number);
    // The committed turn's source is the durable fence: admitting a chapter
    // cannot make that same turn admit another one, including after reload.
    const turnSource = latest?.expected_source_chapter ?? view.session.entry_context.unlocked_through_chapter;
    if (!latest || turnSource !== source || source >= totalChapters || progress.current_chapter < source
      || view.recoverable_turn || view.journal.some(entry => entry.memory_projection_status === 'pending')
      || (latest.memory_projection_status !== 'saved' && latest.memory_projection_status !== 'skipped')
      || view.session.canonical_events.some(event => event.status === 'scheduled' || event.status === 'delayed')) return;
    try {
      if (window.sessionStorage.getItem(worldTurnPendingStorageKey(progress.user_id, novelId))) return;
    } catch { /* The current dashboard lock protects restricted-storage mounts. */ }
    start(view, true);
  };
  const recover = async () => {
    if (!pending || flight.current || isConfirming) return;
    if (!pending.terminal) {
      if (pending.result) {
        setError(undefined);
        setRequestedConfirmation(confirmationLocation);
        setCheckedConfirmation(undefined);
      } else {
        await run(pending);
      }
      return;
    }
    flight.current = true;
    setIsPending(true);
    try {
      const view = await fetchOpenWorld(novelId);
      await synchronize(pending, view, effectiveWorldContext(view.session).unlocked_through_chapter);
      setError(undefined);
    } catch (failure) {
      if (mounted.current && currentScope.current === scope) setError(sourceErrorMessage(failure, "The latest world is not yet restored. Try again later."));
    } finally { finishFlight(); }
  };
  const continueOriginalReading = async (totalChapters: number) => {
    if (!pending || flight.current || isConfirming || !progress?.user_id) return;
    flight.current = true; setIsPending(true); setError(undefined);
    try {
      const fresh = await fetchReadingProgress(novelId);
      if (!mounted.current || currentScope.current !== scope || fresh.user_id !== progress.user_id) return;
      const next = Math.max(routeChapter ?? fresh.current_chapter, fresh.current_chapter) + 1;
      if (next > totalChapters) throw new UiMessageError({ key: "You reached the original's last chapter. Continue confirming world admission." });
      const advanced = await advanceReadingProgress(novelId, next);
      if (!mounted.current || currentScope.current !== scope || advanced.user_id !== progress.user_id) return;
      queryClient.setQueryData(readingProgressKeys.detail(novelId), advanced);
      navigate(`/reader/${novelId}/${advanced.current_chapter}`);
      // Keep the unresolved source identity. Reading the original source never
      // fabricates another admission or abandons a possibly committed operation.
    } catch (failure) {
      if (mounted.current && currentScope.current === scope) setError(sourceErrorMessage(failure, "Original reading progress could not be restored. Try again."));
    } finally {
      finishFlight();
    }
  };
  return { continueOriginalReading, locked: Boolean(pending) || isPending, pending, isPending, isConfirming, error, errorNotice, start, advanceIfReady, recover };
}
