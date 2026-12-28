import { beforeEach as beforeLocaleTest } from 'vitest';
import { setLocale } from '@/shared/lib/i18n';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { createChatStream, type ChatStreamOptions } from '@/shared/api/client';

const streams = vi.hoisted(() => [] as Array<ChatStreamOptions & { cancel: ReturnType<typeof vi.fn> }>);

vi.mock('@/shared/api/client', () => ({
  createChatStream: vi.fn((options: ChatStreamOptions) => {
    const cancel = vi.fn();
    streams.push({ ...options, cancel });
    return cancel;
  }),
}));

import { chatSessionKey, useChatStore } from './useChatStore';

const SELF_SESSION = chatSessionKey('character', 'self');
const CHARACTER_A_ID = '10000000-0000-4000-8000-000000000001';
const CHARACTER_B_ID = '10000000-0000-4000-8000-000000000002';

function send(message = 'private', readerIdentityScope = 'self') {
  return useChatStore.getState().sendMessage({
    characterId: 'character',
    novelId: 'novel',
    message,
    readerIdentityScope,
    currentChapter: 1,
  });
}

describe('chat turn isolation', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    streams.length = 0;
    let uuid = 0;
    vi.spyOn(crypto, 'randomUUID').mockImplementation(
      () => `00000000-0000-4000-8000-${String(++uuid).padStart(12, '0')}`,
    );
    useChatStore.setState({
      messages: {},
      streamingText: {},
      cancelStream: {},
      activeTurn: {},
      failedTurn: {},
    });
  });

  it('keeps a failed turn until its original id is retried', () => {
    send('first');
    const first = streams[0];
    first.onChunk('partial');
    first.onError({ code: 'stream_error', message: 'try again' });

    send('replacement');

    expect(streams).toHaveLength(1);
    expect(useChatStore.getState().messages[SELF_SESSION].map(message => message.content))
      .toEqual(['first']);
    expect(useChatStore.getState().failedTurn[SELF_SESSION]?.turnId).toBe(first.turnId);
    expect(useChatStore.getState().activeTurn[SELF_SESSION]?.turnId).toBeUndefined();

    useChatStore.getState().retryMessage(SELF_SESSION);
    const retry = streams[1];

    expect(retry.turnId).toBe(first.turnId);
    expect(useChatStore.getState().messages[SELF_SESSION]).toHaveLength(1);
    retry.onChunk('retrying partial');
    expect(useChatStore.getState().streamingText[SELF_SESSION]).toBe('retrying partial');
    retry.onRetry?.();
    expect(useChatStore.getState().streamingText[SELF_SESSION]).toBe('');
    retry.onChunk('complete');
    retry.onDone({ turnId: first.turnId, replayed: true, legacy: false });
    expect(useChatStore.getState().messages[SELF_SESSION].map(message => message.role)).toEqual([
      'user',
      'character',
    ]);
  });

  it('refuses to replace an active turn before it becomes retryable', () => {
    send('first');
    const first = streams[0];
    const accepted = send('second');

    expect(accepted).toBe(false);
    expect(streams).toHaveLength(1);
    expect(first.cancel).not.toHaveBeenCalled();
    first.onChunk('late secret');

    expect(useChatStore.getState().streamingText[SELF_SESSION]).toBe('late secret');
    expect(useChatStore.getState().messages[SELF_SESSION].map(message => message.content))
      .toEqual(['first']);
    expect(useChatStore.getState().activeTurn[SELF_SESSION]?.turnId).toBe(first.turnId);
  });

  it('binds sends to the exact chapter and adopted UUID, omitting that id for self', () => {
    send('self-bound');
    expect(streams[0].payload).toEqual({
      novel_id: 'novel',
      message: 'self-bound',
      reader_identity: undefined,
      current_chapter: 1,
      expected_chapter: 1,
    });

    send('character-bound', `character:${CHARACTER_A_ID}`);
    expect(streams[1].payload).toMatchObject({
      expected_chapter: 1,
      expected_reader_character_id: CHARACTER_A_ID,
    });
    expect(send('invalid-id', 'character:not-a-uuid')).toBe(false);
    expect(streams).toHaveLength(2);
  });

  it('does not retry a changed reading context and clears it only after refresh', () => {
    send('stale-context');
    const stale = streams[0];
    stale.onError({ code: 'reading_context_changed', message: 'HTTP 409' });

    useChatStore.getState().retryMessage(SELF_SESSION);
    expect(streams).toHaveLength(1);
    expect(useChatStore.getState().failedTurn[SELF_SESSION]?.turnId).toBe(stale.turnId);

    useChatStore.getState().discardFailedTurn(SELF_SESSION, 'other-turn');
    expect(useChatStore.getState().failedTurn[SELF_SESSION]?.turnId).toBe(stale.turnId);
    useChatStore.getState().discardFailedTurn(SELF_SESSION, stale.turnId);
    expect(useChatStore.getState().failedTurn[SELF_SESSION]).toBeUndefined();
    expect(useChatStore.getState().messages[SELF_SESSION]).toEqual([]);
    expect(send('new-context')).toBe(true);
    expect(streams).toHaveLength(2);
  });

  it('keeps a cancelled turn retryable and ignores its late callbacks', () => {
    send();
    const stream = streams[0];

    useChatStore.getState().cancelMessage(SELF_SESSION);
    stream.onChunk('late secret');
    stream.onDone({ turnId: stream.turnId, replayed: false, legacy: false });

    const state = useChatStore.getState();
    expect(stream.cancel).toHaveBeenCalledOnce();
    expect(state.streamingText[SELF_SESSION]).toBe('');
    expect(state.messages[SELF_SESSION]).toHaveLength(1);
    expect(state.failedTurn[SELF_SESSION]?.turnId).toBe(stream.turnId);
  });

  it('ignores a cancelled attempt that delivers text after a same-key retry', () => {
    const state = useChatStore.getState;
    expect(send('question')).toBe(true);
    const first = streams[0];
    state().cancelMessage(SELF_SESSION, first.turnId);
    state().retryMessage(SELF_SESSION);
    const retry = streams[1];

    expect(streams).toHaveLength(2);
    expect(first.cancel).toHaveBeenCalledOnce();
    expect(retry.turnId).toBe(first.turnId);
    expect(retry.payload).toEqual(first.payload);
    expect(state().messages[SELF_SESSION].map(message => message.content)).toEqual(['question']);

    first.onChunk('old ');
    retry.onChunk('new');
    retry.onDone({ turnId: retry.turnId, replayed: true, legacy: false });

    expect(state().messages[SELF_SESSION].map(message => [message.role, message.content]))
      .toEqual([['user', 'question'], ['character', 'new']]);
  });

  const scopes = ['self', `character:${CHARACTER_A_ID}`];
  const lateCallbacks = ['chunk', 'retry', 'done', 'error'] as const;
  it.each(scopes.flatMap(scope => ['cancel', 'failure'].flatMap(end =>
    lateCallbacks.map(callback => ({ scope, end, callback })),
  )))('ignores a stale $callback after $end and retry in $scope', ({ scope, end, callback }) => {
    const state = useChatStore.getState;
    const session = chatSessionKey('character', scope);
    const otherScope = scope === 'self' ? scopes[1] : 'self';
    const otherSession = chatSessionKey('character', otherScope);
    expect(send('question', scope)).toBe(true);
    expect(send('parallel question', otherScope)).toBe(true);
    const [first, parallel] = streams;
    if (end === 'cancel') {
      state().cancelMessage(session, first.turnId);
    } else {
      first.onError({ code: 'stream_error', message: 'try again' });
    }
    state().retryMessage(session);
    const retry = streams[2];
    expect(retry.turnId).toBe(first.turnId);
    expect(retry.payload).toEqual(first.payload);
    retry.onChunk('fresh ');
    parallel.onChunk('parallel reply');

    const before = state();
    const stale = {
      chunk: () => first.onChunk('stale text'),
      retry: () => first.onRetry?.(),
      done: () => first.onDone({ turnId: first.turnId, replayed: false, legacy: false }),
      error: () => first.onError({ code: 'stream_error', message: 'stale failure' }),
    };
    stale[callback]();
    expect(state()).toBe(before);
    expect(state().streamingText[session]).toBe('fresh ');
    expect(state().streamingText[otherSession]).toBe('parallel reply');

    retry.onChunk('reply');
    retry.onDone({ turnId: retry.turnId, replayed: true, legacy: false });
    parallel.onDone({ turnId: parallel.turnId, replayed: false, legacy: false });
    expect(state().messages[session].map(message => message.content)).toEqual(['question', 'fresh reply']);
    expect(state().messages[otherSession].map(message => message.content))
      .toEqual(['parallel question', 'parallel reply']);
  });

  it('ignores a completion acknowledgement for a different turn', () => {
    send('question');
    const stream = streams[0];
    stream.onChunk('reply');
    const before = useChatStore.getState();
    stream.onDone({ turnId: 'other-turn', replayed: false, legacy: false });
    expect(useChatStore.getState()).toBe(before);
    stream.onDone({ turnId: stream.turnId, replayed: false, legacy: false });
    expect(useChatStore.getState().messages[SELF_SESSION].map(message => message.content))
      .toEqual(['question', 'reply']);
  });

  it('keeps the active retry cancellation handle when the old invocation returns late', () => {
    const state = useChatStore.getState;
    const staleCancel = vi.fn();
    vi.mocked(createChatStream).mockImplementationOnce(options => {
      options.onError({ code: 'stream_error', message: 'try again' });
      state().retryMessage(SELF_SESSION);
      return staleCancel;
    });
    expect(send()).toBe(true);
    expect(streams).toHaveLength(1);
    expect(state().cancelStream[SELF_SESSION]).toBe(streams[0].cancel);
    state().cancelMessage(SELF_SESSION, 'other-turn');
    expect(streams[0].cancel).not.toHaveBeenCalled();
    state().cancelMessage(SELF_SESSION, streams[0].turnId);
    expect(streams[0].cancel).toHaveBeenCalledOnce();
    expect(staleCancel).not.toHaveBeenCalled();
  });

  it('cancels active streams and ignores their late callbacks after reset', () => {
    send();
    const stream = streams[0];

    useChatStore.getState().reset();
    stream.onChunk('late secret');
    stream.onDone({ turnId: stream.turnId, replayed: false, legacy: false });

    expect(stream.cancel).toHaveBeenCalledOnce();
    expect(useChatStore.getState().messages).toEqual({});
    expect(useChatStore.getState().streamingText).toEqual({});
  });

  it('isolates self and character identities while retaining the same character identity session', () => {
    const characterAScope = `character:${CHARACTER_A_ID}`;
    const characterBScope = `character:${CHARACTER_B_ID}`;
    const characterASession = chatSessionKey('character', characterAScope);
    const characterBSession = chatSessionKey('character', characterBScope);

    send('self-only');
    send('character-a-only', characterAScope);

    expect(useChatStore.getState().messages[SELF_SESSION].map(item => item.content))
      .toEqual(['self-only']);
    expect(useChatStore.getState().messages[characterASession].map(item => item.content))
      .toEqual(['character-a-only']);
    expect(useChatStore.getState().messages[characterBSession]).toBeUndefined();

    const characterAStream = streams[1];
    characterAStream.onChunk('reply');
    characterAStream.onDone({
      turnId: characterAStream.turnId,
      replayed: false,
      legacy: false,
    });
    send('same-character', characterAScope);

    expect(useChatStore.getState().messages[characterASession].map(item => item.content))
      .toEqual(['character-a-only', 'reply', 'same-character']);
    expect(useChatStore.getState().messages[SELF_SESSION].map(item => item.content))
      .toEqual(['self-only']);
  });
});

// This suite retains the Simplified Chinese journey; locale tests cover the English default.
beforeLocaleTest(() => setLocale('zh-CN'));
