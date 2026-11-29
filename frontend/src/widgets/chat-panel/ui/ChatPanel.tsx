import { displayMessage, translate as t, useLocale } from '@/shared/lib/i18n';
import React, { useState, useRef, useEffect, useLayoutEffect, useId, useCallback } from 'react';
import { motion } from 'framer-motion';
import { Send, X, Minimize2, Maximize2, Brain } from 'lucide-react';
import ReactMarkdown, { type Components } from 'react-markdown';
import {
  chatSessionKey,
  chatViewNeedsRefresh,
  useChatHistory,
  useChatStore,
} from '@/features/character-chat';
import type { Character, ChatMessage } from '@/shared/types';
import { useReducedMotionPreference } from '@/shared/lib/reducedMotion';
import { getApiErrorCode } from '@/shared/api/client';
import { readerCharacterIdFromScope } from '@/shared/lib/readerIdentityScope';

const EMPTY_MESSAGES: ChatMessage[] = [];
const SAFE_MARKDOWN_COMPONENTS: Components = {
  img: ({ alt }) => <span>{alt}</span>,
};
type ReadingContextRecovery = 'progress' | 'progress_failed' | 'history' | 'history_failed';

export function ChatMarkdown({ children }: { children: string }) {
  useLocale();
  return <ReactMarkdown components={SAFE_MARKDOWN_COMPONENTS}>{children}</ReactMarkdown>;
}

export function mergeVisibleChatMessages(
  history: ChatMessage[],
  session: ChatMessage[],
  currentChapter: number,
) {
  const seen = new Set<string>();
  return [...history, ...session].filter(message => {
    const chapterContext = message.chapter_context;
    if (
      typeof chapterContext !== 'number'
      || !Number.isSafeInteger(chapterContext)
      || chapterContext < 1
      || chapterContext > currentChapter
    ) return false;
    const key = message.turn_id ? `${message.turn_id}:${message.role}` : message.id;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

interface ChatPanelProps {
  character: Character;
  novelId: string;
  currentChapter: number;
  readerIdentity?: string;
  readerIdentityScope: string;
  canChat: boolean;
  canReadHistory?: boolean;
  chatUnavailableReason?: 'read_more' | 'self_mode';
  onRefreshReadingContext?: () => Promise<'changed' | 'unchanged' | false>;
  isOpen: boolean;
  returnFocusRef?: React.RefObject<HTMLElement | null>;
  onClose: () => void;
}

export function ChatPanel({
  character,
  novelId,
  currentChapter,
  readerIdentity,
  readerIdentityScope,
  canChat,
  canReadHistory = canChat,
  chatUnavailableReason,
  onRefreshReadingContext,
  isOpen,
  returnFocusRef,
  onClose,
}: ChatPanelProps) {
  useLocale();
  const [input, setInput] = useState('');
  const [isMinimized, setIsMinimized] = useState(false);
  const [contextRecovery, setContextRecovery] = useState<ReadingContextRecovery | null>(null);
  const startedContextRecovery = useRef(false);
  const messagesRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const returnTriggerRef = useRef<HTMLElement | null>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const titleId = useId();
  const reducedMotion = useReducedMotionPreference();

  const sessionKey = chatSessionKey(character.id, readerIdentityScope);
  const sessionMessages = useChatStore(state => state.messages[sessionKey]) ?? EMPTY_MESSAGES;
  const rawStreamText = useChatStore(state => state.streamingText[sessionKey]) || '';
  const isCharacterStreaming = useChatStore(state => state.isStreaming[sessionKey]) || false;
  const activeTurn = useChatStore(state => state.activeTurn[sessionKey]);
  const failedTurn = useChatStore(state => state.failedTurn[sessionKey]);
  const activeTurnIdRef = useRef(activeTurn?.turnId);
  activeTurnIdRef.current = activeTurn?.turnId;
  const sendMessage = useChatStore(state => state.sendMessage);
  const retryMessage = useChatStore(state => state.retryMessage);
  const cancelMessage = useChatStore(state => state.cancelMessage);
  const discardFailedTurn = useChatStore(state => state.discardFailedTurn);
  const characterMatchesNovel = character.novel_id === novelId;
  const viewReaderCharacterId = readerCharacterIdFromScope(readerIdentityScope);
  const activeTurnMatchesView = activeTurn?.payload.novel_id === novelId
    && (activeTurn.payload.expected_chapter ?? activeTurn.payload.current_chapter) === currentChapter
    && activeTurn.payload.expected_reader_character_id === viewReaderCharacterId;
  const visibleFailedTurn = failedTurn?.payload.novel_id === novelId
    && (failedTurn.payload.expected_chapter ?? failedTurn.payload.current_chapter) === currentChapter
    && failedTurn.payload.expected_reader_character_id === viewReaderCharacterId
    ? failedTurn
    : undefined;
  const failedContextTurnId = visibleFailedTurn && chatViewNeedsRefresh(visibleFailedTurn.error.code)
    ? visibleFailedTurn.turnId
    : undefined;
  const history = useChatHistory(
    character.id,
    currentChapter,
    readerIdentityScope,
    isOpen && canReadHistory && characterMatchesNovel && !contextRecovery && !failedContextTurnId,
  );
  const historyContextChanged = chatViewNeedsRefresh(getApiErrorCode(history.error));
  const hasContextConflict = Boolean(failedContextTurnId || historyContextChanged);
  const contextBlocked = hasContextConflict || contextRecovery !== null;
  const isCurrentlyStreaming = isCharacterStreaming && activeTurnMatchesView && canReadHistory && !contextBlocked;
  const currentStreamText = isCurrentlyStreaming ? rawStreamText : '';
  const hasUnresolvedTurn = activeTurn !== undefined || failedTurn !== undefined;
  const charMessages = characterMatchesNovel && canReadHistory && !contextBlocked
    ? mergeVisibleChatMessages(
      history.data ?? EMPTY_MESSAGES,
      sessionMessages,
      currentChapter,
    )
    : EMPTY_MESSAGES;
  const historyReady = canReadHistory && !contextBlocked && !history.isLoading && !history.isError;
  const uncommittedTurnId = activeTurn?.turnId ?? failedTurn?.turnId;
  const pendingUserMessage = charMessages.find(message => (
    uncommittedTurnId && message.turn_id === uncommittedTurnId && message.role === 'user'
  ));

  const recoverHistory = useCallback(async () => {
    setContextRecovery('history');
    let failure: unknown;
    try {
      const refreshed = await history.refetch();
      if (refreshed.isSuccess) {
        if (failedContextTurnId) discardFailedTurn(sessionKey, failedContextTurnId);
        setContextRecovery(null);
        return;
      }
      failure = refreshed.error;
    } catch (error) {
      failure = error;
    }
    setContextRecovery(chatViewNeedsRefresh(getApiErrorCode(failure))
      ? 'progress_failed' : 'history_failed');
  }, [discardFailedTurn, failedContextTurnId, history.refetch, sessionKey]);

  const recoverReadingContext = useCallback(async () => {
    if (!onRefreshReadingContext) return;
    setContextRecovery('progress');
    try {
      const result = await onRefreshReadingContext();
      if (result === 'unchanged') {
        await recoverHistory();
        return;
      }
      if (result === 'changed') {
        if (failedContextTurnId) discardFailedTurn(sessionKey, failedContextTurnId);
        return;
      }
    } catch {
      // A rejected read leaves the previous view locked.
    }
    setContextRecovery('progress_failed');
  }, [discardFailedTurn, failedContextTurnId, onRefreshReadingContext, recoverHistory, sessionKey]);

  useEffect(() => {
    const messages = messagesRef.current;
    messages?.scrollTo?.({ top: messages.scrollHeight, behavior: reducedMotion ? 'instant' : 'smooth' });
  }, [charMessages, currentStreamText, reducedMotion]);

  useLayoutEffect(() => {
    if (!isOpen || !characterMatchesNovel) return;
    const trigger = returnFocusRef?.current ?? document.activeElement;
    returnTriggerRef.current = trigger instanceof HTMLElement ? trigger : null;
    const panel = panelRef.current;
    // The history request may still disable the input. Close is always usable.
    closeRef.current?.focus({ preventScroll: true });
    return () => {
      if (panel?.contains(document.activeElement)
        && trigger instanceof HTMLElement && trigger.isConnected) trigger.focus();
    };
  }, [isOpen, characterMatchesNovel, character.id, returnFocusRef]);

  useEffect(() => {
    if (!isOpen) return;
    const dismissOnOutsideFocus = (event: FocusEvent) => {
      if (event.target instanceof Node && !panelRef.current?.contains(event.target)) onClose();
    };
    document.addEventListener('focusin', dismissOnOutsideFocus);
    return () => document.removeEventListener('focusin', dismissOnOutsideFocus);
  }, [isOpen, onClose]);

  useEffect(() => {
    if (activeTurn && (!activeTurnMatchesView || !canReadHistory)) {
      cancelMessage(sessionKey, activeTurn.turnId);
    }
  }, [activeTurn, activeTurnMatchesView, canReadHistory, cancelMessage, sessionKey]);

  useEffect(() => {
    if (!contextBlocked) startedContextRecovery.current = false;
    if (!isOpen || !hasContextConflict || startedContextRecovery.current || !onRefreshReadingContext) return;
    startedContextRecovery.current = true;
    void recoverReadingContext();
  }, [contextBlocked, hasContextConflict, isOpen, onRefreshReadingContext, recoverReadingContext]);

  useEffect(() => () => {
    if (activeTurnIdRef.current) cancelMessage(sessionKey, activeTurnIdRef.current);
  }, [cancelMessage, sessionKey]);

  const handleSend = () => {
    if (!canChat || !historyReady || !input.trim() || isCurrentlyStreaming || hasUnresolvedTurn) return;
    const accepted = sendMessage({
      characterId: character.id,
      novelId,
      message: input.trim(),
      readerIdentity,
      readerIdentityScope,
      currentChapter,
    });
    if (!accepted) return;
    setInput('');
    inputRef.current?.focus();
  };

  const handleClose = () => {
    // Restore before the focused DOM node is removed. Background dismissal
    // calls onClose directly, preserving the user's new focus destination.
    if (returnTriggerRef.current?.isConnected) returnTriggerRef.current.focus();
    onClose();
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      handleSend();
    }
  };

  return (
      isOpen && characterMatchesNovel && (
        <motion.div
          ref={panelRef}
          role="region"
          aria-labelledby={titleId}
          onKeyDown={event => {
            if (event.key === 'Escape') {
              event.stopPropagation();
              handleClose();
            }
          }}
          initial={{ opacity: 0, x: 60, scale: 0.95 }}
          animate={{ opacity: 1, x: 0, scale: 1 }}
          transition={{ duration: 0.25, ease: [0.23, 1, 0.32, 1] }}
          className="fixed right-4 bottom-4 z-50 flex flex-col"
          style={{
            width: 'min(380px, calc(100vw - 2rem))',
            height: isMinimized ? '80px' : 'min(560px, calc(100dvh - 2rem))',
            transition: 'height 250ms cubic-bezier(0.23, 1, 0.32, 1)',
          }}
        >
          <div className="surface-card flex h-full flex-col overflow-y-auto">
            {/* Header */}
            <div
              className="flex shrink-0 items-center gap-3 border-b border-[#e1e3e8] p-4"
            >
              {/* Character avatar */}
              <div className="relative flex-shrink-0">
                {character.avatar_url ? (
                  <img
                    src={character.avatar_url}
                    alt={character.name}
                    className="w-10 h-10 rounded-full object-cover"
                    style={{ border: '2px solid #d2e3fc' }}
                  />
                ) : (
                  <div
                    className="w-10 h-10 rounded-full flex items-center justify-center text-lg font-bold"
                    style={{
                      background: '#0b57d0',
                      border: '2px solid #d2e3fc',
                      color: 'white',
                    }}
                  >
                    {character.name[0]}
                  </div>
                )}
                {/* Online indicator */}
                <div
                  className="absolute -bottom-0.5 -right-0.5 h-3 w-3 animate-pulse rounded-full"
                  style={{ background: '#1e8e3e' }}
                />
              </div>

              <div className="flex-1 min-w-0">
                <h2 id={titleId} className="truncate text-sm font-semibold text-[#1f1f1f]">
                  {t('Chat with {p0}', { p0: character.name })}
                </h2>
                <div className="truncate text-xs text-[#5f6368]">
                  {isCurrentlyStreaming ? (
                    <span className="text-[#0b57d0]" style={{ fontSize: '11px' }}>{t("Thinking…")}</span>
                  ) : (
                    <span>{character.role === 'protagonist' ? t("Protagonist") : t("Characters")}</span>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-1">
                <button
                  onClick={(e) => { e.stopPropagation(); setIsMinimized(!isMinimized); }}
                  aria-label={isMinimized ? t("Expand chat window") : t("Collapse chat window")}
                  aria-expanded={!isMinimized}
                  className="min-h-8 min-w-8 rounded-full p-1.5 text-[#5f6368] transition-colors hover:bg-[#f1f3f4]"
                >
                  {isMinimized ? <Maximize2 size={14} /> : <Minimize2 size={14} />}
                </button>
                <button
                  ref={closeRef}
                  onClick={(e) => { e.stopPropagation(); handleClose(); }}
                  aria-label={t("Close chat")}
                  className="min-h-8 min-w-8 rounded-full p-1.5 text-[#5f6368] transition-colors hover:bg-[#f1f3f4]"
                >
                  <X size={14} />
                </button>
              </div>
            </div>
            <p role="status" aria-label={t("Chat status")} className="sr-only">
              {isCurrentlyStreaming ? t("Generating a reply. Saving is not yet confirmed.") : ''}
            </p>

            {/* Messages */}
            {!isMinimized && (
              <>
                <div
                  ref={messagesRef}
                  className="flex-1 overflow-y-auto p-4 space-y-4"
                  style={{ minHeight: 0 }}
                >
                  {!contextBlocked && canReadHistory && history.isLoading ? (
                    <p role="status" className="py-8 text-center text-sm text-[#5f6368]">
                      {t("Restoring chat history…")}
                    </p>
                  ) : null}
                  {contextBlocked ? (
                    <div role="alert" className="py-8 text-center text-sm text-[#b3261e]">
                      <p>{contextRecovery === 'progress_failed'
                        ? t("Reading progress could not be refreshed. Try again.")
                        : contextRecovery === 'history_failed'
                          ? t("Chat history failed to load. Sending is paused.")
                          : failedContextTurnId
                            ? t("Your reading context changed. Refreshing progress; this message was not retried.")
                            : t("Your reading context changed. Refreshing it before loading history again.")}</p>
                      {contextRecovery === 'progress_failed' && (
                        <button type="button" className="mt-2 underline" onClick={() => void recoverReadingContext()}>
                          {t("Refresh reading progress")}
                        </button>
                      )}
                      {contextRecovery === 'history_failed' && (
                        <button type="button" className="mt-2 underline" onClick={() => void recoverHistory()}>
                          {t("Retry loading")}
                        </button>
                      )}
                    </div>
                  ) : canReadHistory && history.isError ? (
                    <div role="alert" className="py-8 text-center text-sm text-[#b3261e]">
                      <p>{t("Chat history failed to load. Sending is paused.")}</p>
                      <button type="button" className="mt-2 underline" onClick={() => void history.refetch()}>
                        {t("Retry loading")}
                      </button>
                    </div>
                  ) : null}
                  {historyReady && charMessages.length === 0 && (
                    <div className="text-center py-8">
                      <Brain size={32} className="mx-auto mb-3 text-[#0b57d0] opacity-40" />
                      <p className="text-sm text-[#5f6368]">
                        {t('Start a conversation with {p0}', { p0: character.name })}
                      </p>
                      <p className="mt-1 text-xs text-[#5f6368]">
                        {t("Uses committed chat history and available memories")}
                      </p>
                    </div>
                  )}

                  <div role="log" aria-label={t("Saved conversations")} aria-relevant="additions" className="space-y-4">
                  {charMessages.filter(message => !uncommittedTurnId || message.turn_id !== uncommittedTurnId).map((msg) => (
                    <div
                      key={msg.id}
                      className={`flex ${msg.role === 'user' ? 'justify-end' : 'justify-start'} gap-2`}
                    >
                      {msg.role === 'character' && (
                        <div
                          className="w-7 h-7 rounded-full flex-shrink-0 flex items-center justify-center text-xs font-bold mt-1"
                          style={{ background: '#0b57d0', color: 'white' }}
                        >
                          {character.name[0]}
                        </div>
                      )}
                      <div
                        className={`min-w-0 max-w-[80%] [overflow-wrap:anywhere] [&_pre]:overflow-x-auto text-sm leading-relaxed ${
                          msg.role === 'user' ? 'chat-bubble-user' : 'chat-bubble-character'
                        }`}
                      >
                        <ChatMarkdown>{msg.content}</ChatMarkdown>
                      </div>
                    </div>
                  ))}
                  </div>
                  {pendingUserMessage && (
                    <div className="flex justify-end">
                      <div className="chat-bubble-user min-w-0 max-w-[80%] [overflow-wrap:anywhere] [&_pre]:overflow-x-auto text-sm">
                        <span className="sr-only">{t("Saving unconfirmed:")}</span>
                        <ChatMarkdown>{pendingUserMessage.content}</ChatMarkdown>
                      </div>
                    </div>
                  )}

                  {/* Streamed reply */}
                  {isCurrentlyStreaming && currentStreamText && (
                    <div className="flex justify-start gap-2">
                      <div
                        className="w-7 h-7 rounded-full flex-shrink-0 flex items-center justify-center text-xs font-bold mt-1 animate-pulse"
                        style={{ background: '#0b57d0', color: 'white' }}
                      >
                        {character.name[0]}
                      </div>
                      <div className="chat-bubble-character min-w-0 max-w-[80%] [overflow-wrap:anywhere] [&_pre]:overflow-x-auto text-sm leading-relaxed">
                        <ChatMarkdown>{currentStreamText}</ChatMarkdown>
                        <span className="ml-0.5 inline-block h-4 w-1 animate-pulse bg-[#0b57d0]" />
                      </div>
                    </div>
                  )}

                </div>

                {/* Input */}
                <div className="shrink-0 border-t border-[#e1e3e8] p-3">
                  {readerIdentity && (
                    <div className="mb-2 rounded bg-[#e8f0fe] px-2 py-1 text-xs text-[#0b57d0]">
                      {t('Chatting as “{p0}”', { p0: readerIdentity })}
                    </div>
                  )}
                  {!contextBlocked && !canChat && chatUnavailableReason && (
                    <p role="status" className="mb-2 text-xs leading-5 text-[#5f6368]">
                      {chatUnavailableReason === 'read_more'
                        ? t("Read further in the story to unlock sending. Your saved chat history remains available.")
                        : t("Switch to self mode to chat at this point in the story. Character-perspective chat unlocks when the full story context is available. Your saved chat history remains available.")}
                    </p>
                  )}
                  {!contextBlocked && visibleFailedTurn && !isCurrentlyStreaming && (
                    <div
                      className="mb-2 flex items-center justify-between gap-2 rounded bg-[#fce8e6] px-2 py-1.5 text-xs text-[#b3261e]"
                      role="alert"
                    >
                      <span>{displayMessage(visibleFailedTurn.error.uiMessage ?? visibleFailedTurn.error.message)}</span>
                      <button
                        type="button"
                        className="shrink-0 underline disabled:opacity-50"
                        disabled={!canChat || !historyReady}
                        onClick={() => retryMessage(sessionKey)}
                      >
                        {t("Retry")}
                      </button>
                    </div>
                  )}
                  {!contextBlocked && failedTurn && !visibleFailedTurn && !isCurrentlyStreaming && (
                    <div
                      className="mb-2 rounded bg-[#fce8e6] px-2 py-1.5 text-xs text-[#b3261e]"
                      role="alert"
                    >
                      {t('Chapter {p0} has an unfinished message. Return to that chapter and retry before sending another.', { p0: failedTurn.payload.current_chapter })}
                    </div>
                  )}
                  <div className="flex gap-2 items-end">
                    <textarea
                      ref={inputRef}
                      value={contextBlocked ? '' : input}
                      onChange={(e) => setInput(e.target.value)}
                      onKeyDown={handleKeyDown}
                      placeholder={t("Say to {p0}…", { p0: character.name })}
                      aria-label={t("Say to {p0}…", { p0: character.name })}
                      rows={2}
                      maxLength={4000}
                      className="field-control min-w-0 flex-1 resize-none text-sm"
                      style={{ fontFamily: 'var(--font-body)' }}
                      disabled={!canChat || !historyReady || isCurrentlyStreaming || hasUnresolvedTurn}
                    />
                    {isCurrentlyStreaming && (
                      <button
                        type="button"
                        onClick={() => cancelMessage(sessionKey)}
                        className="flex-shrink-0 rounded-full bg-[#fce8e6] px-3 py-2.5 text-xs font-semibold text-[#b3261e] transition-colors hover:bg-[#f9dedc]"
                      >
                        {t("Stop")}
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={handleSend}
                      aria-label={t("Send message")}
                      disabled={!canChat || !historyReady || !input.trim() || isCurrentlyStreaming || hasUnresolvedTurn}
                      className="flex-shrink-0 rounded-full bg-[#0b57d0] p-2.5 text-white hover:bg-[#0842a0] disabled:cursor-not-allowed disabled:bg-[#c4c7c5] disabled:text-[#747775]"
                    >
                      <Send size={16} />
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>
        </motion.div>
      )
  );
}
