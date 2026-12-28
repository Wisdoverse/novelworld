import type { UiMessage } from '@/shared/lib/i18n';
import { create } from 'zustand';

import {
  createChatStream,
  type ChatStreamError,
  type ChatStreamPayload,
} from '@/shared/api/client';
import type { ChatMessage } from '@/shared/types';
import { readerCharacterIdFromScope } from '@/shared/lib/readerIdentityScope';

export function chatViewNeedsRefresh(code?: string): boolean {
  return code === 'reading_context_changed' || code === 'not_found';
}

interface ChatTurn {
  turnId: string;
  sessionKey: string;
  characterId: string;
  payload: ChatStreamPayload;
}

interface FailedChatTurn extends ChatTurn {
  error: ChatStreamError & { uiMessage?: UiMessage };
}

interface ChatState {
  messages: Record<string, ChatMessage[]>;
  streamingText: Record<string, string>;
  cancelStream: Record<string, (() => void) | null>;
  activeTurn: Record<string, ChatTurn | undefined>;
  failedTurn: Record<string, FailedChatTurn | undefined>;

  sendMessage: (params: {
    characterId: string;
    novelId: string;
    message: string;
    readerIdentity?: string;
    readerIdentityScope: string;
    currentChapter: number;
  }) => boolean;
  retryMessage: (sessionKey: string) => void;
  discardFailedTurn: (sessionKey: string, turnId: string) => void;
  cancelMessage: (sessionKey: string, expectedTurnId?: string) => void;
  addMessage: (sessionKey: string, message: ChatMessage) => void;
  clearMessages: (sessionKey: string) => void;
  reset: () => void;
}

export const chatSessionKey = (characterId: string, readerIdentityScope: string) =>
  `${characterId}:${readerIdentityScope}`;

export const useChatStore = create<ChatState>((set, get) => {
  const activateTurn = (state: ChatState, turn: ChatTurn) => ({
    streamingText: { ...state.streamingText, [turn.sessionKey]: '' },
    cancelStream: { ...state.cancelStream, [turn.sessionKey]: null },
    activeTurn: { ...state.activeTurn, [turn.sessionKey]: turn },
    failedTurn: { ...state.failedTurn, [turn.sessionKey]: undefined },
  });

  const startTurn = (turn: ChatTurn) => {
    const { characterId, sessionKey, turnId, payload } = turn;
    const cancel = createChatStream({
      characterId,
      turnId,
      payload,
      onChunk: chunk => set(state => {
        if (state.activeTurn[sessionKey] !== turn) return state;
        return {
          streamingText: {
            ...state.streamingText,
            [sessionKey]: (state.streamingText[sessionKey] || '') + chunk,
          },
        };
      }),
      onRetry: () => set(state => {
        if (state.activeTurn[sessionKey] !== turn) return state;
        return {
          streamingText: { ...state.streamingText, [sessionKey]: '' },
        };
      }),
      onDone: result => set(state => {
        if (state.activeTurn[sessionKey] !== turn || result.turnId !== turnId) return state;
        const finalText = state.streamingText[sessionKey] || '';
        const characterMessage: ChatMessage = {
          id: crypto.randomUUID(),
          turn_id: turnId,
          role: 'character',
          content: finalText,
          character_id: characterId,
          chapter_context: payload.current_chapter,
          created_at: new Date().toISOString(),
        };
        return {
          messages: {
            ...state.messages,
            [sessionKey]: [...(state.messages[sessionKey] || []), characterMessage],
          },
          streamingText: { ...state.streamingText, [sessionKey]: '' },
          cancelStream: { ...state.cancelStream, [sessionKey]: null },
          activeTurn: { ...state.activeTurn, [sessionKey]: undefined },
          failedTurn: { ...state.failedTurn, [sessionKey]: undefined },
        };
      }),
      onError: error => set(state => {
        if (state.activeTurn[sessionKey] !== turn) return state;
        return {
          streamingText: { ...state.streamingText, [sessionKey]: '' },
          cancelStream: { ...state.cancelStream, [sessionKey]: null },
          activeTurn: { ...state.activeTurn, [sessionKey]: undefined },
          failedTurn: { ...state.failedTurn, [sessionKey]: { ...turn, error } },
        };
      }),
    });

    set(state => {
      if (state.activeTurn[sessionKey] !== turn) return state;
      return {
        cancelStream: { ...state.cancelStream, [sessionKey]: cancel },
      };
    });
  };

  return {
    messages: {},
    streamingText: {},
    cancelStream: {},
    activeTurn: {},
    failedTurn: {},

    addMessage: (sessionKey, message) => set(state => ({
      messages: {
        ...state.messages,
        [sessionKey]: [...(state.messages[sessionKey] || []), message],
      },
    })),

    clearMessages: sessionKey => set(state => ({
      messages: { ...state.messages, [sessionKey]: [] },
    })),

    reset: () => {
      Object.values(get().cancelStream).forEach(cancel => cancel?.());
      set({
        messages: {},
        streamingText: {},
        cancelStream: {},
        activeTurn: {},
        failedTurn: {},
      });
    },

    sendMessage: ({
      characterId,
      novelId,
      message,
      readerIdentity,
      readerIdentityScope,
      currentChapter,
    }) => {
      const sessionKey = chatSessionKey(characterId, readerIdentityScope);
      const state = get();
      if (state.activeTurn[sessionKey] || state.failedTurn[sessionKey]) return false;
      const expectedReaderCharacterId = readerIdentityScope === 'self'
        ? undefined
        : readerCharacterIdFromScope(readerIdentityScope);
      if (readerIdentityScope === 'unresolved'
        || (readerIdentityScope !== 'self' && !expectedReaderCharacterId)) return false;
      const turn: ChatTurn = {
        turnId: crypto.randomUUID(),
        sessionKey,
        characterId,
        payload: {
          novel_id: novelId,
          message,
          reader_identity: readerIdentity,
          current_chapter: currentChapter,
          expected_chapter: currentChapter,
          ...(expectedReaderCharacterId
            ? { expected_reader_character_id: expectedReaderCharacterId }
            : {}),
        },
      };
      const userMessage: ChatMessage = {
        id: crypto.randomUUID(),
        turn_id: turn.turnId,
        role: 'user',
        content: message,
        character_id: characterId,
        chapter_context: currentChapter,
        created_at: new Date().toISOString(),
      };

      set(state => ({
        messages: {
          ...state.messages,
          [sessionKey]: [...(state.messages[sessionKey] || []), userMessage],
        },
        ...activateTurn(state, turn),
      }));
      startTurn(turn);
      return true;
    },

    retryMessage: sessionKey => {
      const failed = get().failedTurn[sessionKey];
      if (!failed || chatViewNeedsRefresh(failed.error.code)) return;
      get().cancelStream[sessionKey]?.();
      const turn: ChatTurn = {
        turnId: failed.turnId,
        sessionKey,
        characterId: failed.characterId,
        payload: failed.payload,
      };
      set(state => activateTurn(state, turn));
      startTurn(turn);
    },

    discardFailedTurn: (sessionKey, turnId) => set(state => {
      if (state.failedTurn[sessionKey]?.turnId !== turnId) return state;
      return {
        messages: {
          ...state.messages,
          [sessionKey]: (state.messages[sessionKey] || [])
            .filter(message => message.turn_id !== turnId),
        },
        failedTurn: { ...state.failedTurn, [sessionKey]: undefined },
      };
    }),

    cancelMessage: (sessionKey, expectedTurnId) => {
      const state = get();
      const turn = state.activeTurn[sessionKey];
      if (expectedTurnId && turn?.turnId !== expectedTurnId) return;
      state.cancelStream[sessionKey]?.();
      set(current => ({
        streamingText: { ...current.streamingText, [sessionKey]: '' },
        cancelStream: { ...current.cancelStream, [sessionKey]: null },
        activeTurn: { ...current.activeTurn, [sessionKey]: undefined },
        failedTurn: {
          ...current.failedTurn,
          [sessionKey]: turn ? {
            ...turn,
            error: { code: 'cancelled', message: 'Receiving stopped. You can retry this message.',
              uiMessage: { key: 'Receiving stopped. You can retry this message.' } },
          } : current.failedTurn[sessionKey],
        },
      }));
    },
  };
});
