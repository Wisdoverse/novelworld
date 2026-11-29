import { translate as t, useLocale } from '@/shared/lib/i18n';
import { useEffect, useState } from 'react';
import { useParams, useNavigate } from 'react-router-dom';
import { characterChatUnavailableReason, useCharacters, useSourceRelationships } from '@/entities/novel';
import { useReadingProgress, useResetReaderIdentity } from '@/entities/reading-progress';
import { CharacterCard } from '@/widgets/character-card';
import { ChatPanel } from '@/widgets/chat-panel';
import { useAuthStore } from '@/features/auth';
import { getApiErrorCode } from '@/shared/api/client';
import { getReaderIdentityScope, isReaderCharacterId } from '@/shared/lib/readerIdentityScope';
import { LanguageSwitcher } from '@/shared/ui/LanguageSwitcher';
import { SourceRelationships } from '@/widgets/source-relationships';
import { AlertCircle, ArrowLeft, Users } from 'lucide-react';

export function CharactersPage() {
  useLocale();
  const { novelId } = useParams<{ novelId: string }>();
  const navigate = useNavigate();
  const { user } = useAuthStore();
  const {
    data: readingProgress,
    isLoading: isProgressLoading,
    isFetching: isProgressFetching,
    isError: isProgressError,
    error: progressError,
    refetch: refetchProgress,
  } = useReadingProgress(novelId || '');
  const resetReaderIdentity = useResetReaderIdentity(novelId || '');
  const identityType = readingProgress?.reader_identity_type;
  const readerCharacterId = identityType === 'character'
    && isReaderCharacterId(readingProgress?.reader_character_id)
    ? readingProgress.reader_character_id
    : undefined;
  const readerIdentityScope = getReaderIdentityScope(readingProgress);
  const readerIdentityUnavailable = getApiErrorCode(progressError)
    === 'reader_identity_unavailable';
  const {
    data: characters,
    isLoading,
    isError: isCharactersError,
    refetch: refetchCharacters,
  } = useCharacters(
    novelId || '',
    readingProgress?.current_chapter ?? 0,
    true,
    identityType,
    readerIdentityScope,
  );
  const canReadSourceRelationships = Boolean(
    user?.id
      && novelId
      && readingProgress
      && Number.isSafeInteger(readingProgress.current_chapter)
      && readingProgress.current_chapter >= 1
      && !isProgressLoading
      && !isProgressFetching
      && !isProgressError,
  );
  const sourceRelationships = useSourceRelationships(
    user?.id,
    novelId || '',
    readingProgress?.current_chapter ?? 0,
    canReadSourceRelationships,
  );
  const [chatCharacterId, setChatCharacterId] = useState<string | null>(null);
  const [isChatOpen, setIsChatOpen] = useState(false);
  const chatCharacter = chatCharacterId
    ? characters?.find(character => character.id === chatCharacterId) ?? null
    : null;
  const chatCharacterIsAvailable = Boolean(chatCharacter);
  const canReadChatHistory = Boolean(
    readingProgress
      && !isProgressLoading
      && !isProgressFetching
      && !isProgressError
      && readerIdentityScope !== 'unresolved'
      && (identityType === 'self' || readerCharacterId !== undefined),
  );
  const chatUnavailableReason = chatCharacter
    ? characterChatUnavailableReason(chatCharacter, readingProgress?.current_chapter ?? 0, identityType)
    : undefined;

  useEffect(() => {
    if (chatCharacterId && characters && !chatCharacterIsAvailable) {
      setChatCharacterId(null);
    }
  }, [characters, chatCharacterId, chatCharacterIsAvailable]);

  if (!novelId || !user) return null;

  return (
    <main className="app-surface min-h-screen px-4 py-8 sm:px-6 sm:py-10">
      <div className="max-w-6xl mx-auto">
        <header className="mb-8 flex items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3 sm:gap-4">
            <button
              onClick={() => navigate(-1)}
              className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full text-[#0b57d0] transition-colors hover:bg-[#e8f0fe]"
              aria-label={t("Back")}
            >
              <ArrowLeft size={20} />
            </button>
            <div className="min-w-0">
              <p className="text-sm font-medium text-[#0b57d0]">{t("Character relationships")}</p>
              <h1 className="mt-1 text-3xl font-medium tracking-[-0.02em] text-[#1f1f1f]">{t("Character list")}</h1>
            </div>
          </div>
          <LanguageSwitcher />
        </header>

        {isLoading || isProgressLoading ? (
          <div className="surface-card flex items-center justify-center gap-3 py-20 text-sm text-[#5f6368]">
            <div className="h-5 w-5 animate-spin rounded-full border-2 border-[#0b57d0] border-t-transparent" />
            {t("Loading characters…")}
          </div>
        ) : isProgressError && !readingProgress ? (
          <div className="surface-card px-6 py-16 text-center" role="alert">
            <span className="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-[#fce8e6] text-[#b3261e]">
              <AlertCircle size={24} aria-hidden="true" />
            </span>
            <h2 className="mt-5 text-xl font-semibold text-[#1f1f1f]">{t("Cannot load characters right now")}</h2>
            <p className="mx-auto mt-2 max-w-md text-sm leading-6 text-[#5f6368]">{t("Reading context could not be restored. Your data remains safe; try again later.")}</p>
            {readerIdentityUnavailable ? (
              <button
                className="primary-action mt-6"
                disabled={resetReaderIdentity.isPending}
                onClick={() => resetReaderIdentity.mutate()}
              >
                {t("Continue as yourself")}
              </button>
            ) : (
              <button className="primary-action mt-6" onClick={() => refetchProgress()}>{t("Retry")}</button>
            )}
          </div>
        ) : isCharactersError && !characters ? (
          <div className="surface-card px-6 py-16 text-center" role="alert">
            <span className="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-[#fce8e6] text-[#b3261e]">
              <AlertCircle size={24} aria-hidden="true" />
            </span>
            <h2 className="mt-5 text-xl font-semibold text-[#1f1f1f]">{t("Cannot load characters right now")}</h2>
            <p className="mx-auto mt-2 max-w-md text-sm leading-6 text-[#5f6368]">{t("Character data failed to load. Reload it.")}</p>
            <button className="primary-action mt-6" onClick={() => refetchCharacters()}>{t("Retry")}</button>
          </div>
        ) : !characters?.length ? (
          <div className="surface-card px-6 py-16 text-center">
            <Users size={40} className="mx-auto text-[#7b8db7]" aria-hidden="true" />
            <h2 className="mt-4 text-lg font-semibold text-[#1f1f1f]">{t("No characters yet")}</h2>
            <p className="mt-2 text-sm text-[#5f6368]">{t("Characters will appear when novel parsing completes.")}</p>
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-5 sm:grid-cols-2 md:grid-cols-3 lg:grid-cols-4">
            {characters.map((char) => (
              <CharacterCard
                key={char.id}
                character={char}
                onTalk={(c) => {
                  if (readingProgress) {
                    setChatCharacterId(c.id);
                    setIsChatOpen(true);
                  }
                }}
              />
            ))}
          </div>
        )}

        {canReadSourceRelationships ? (
          <SourceRelationships
            novelId={novelId}
            graph={sourceRelationships.data}
            isLoading={sourceRelationships.isPending}
            isError={sourceRelationships.isError}
            onRetry={() => void sourceRelationships.refetch()}
          />
        ) : null}
      </div>

      {chatCharacter && (
        <ChatPanel
          key={`${novelId}:${chatCharacter.id}:${readerIdentityScope}:${readingProgress?.current_chapter}`}
          character={chatCharacter}
          novelId={novelId}
          currentChapter={readingProgress?.current_chapter || 1}
          readerIdentity={readingProgress?.reader_identity}
          readerIdentityScope={readerIdentityScope}
          canChat={chatCharacterIsAvailable && !chatUnavailableReason
            && (identityType === 'self' || readerCharacterId !== undefined)}
          canReadHistory={canReadChatHistory}
          chatUnavailableReason={chatUnavailableReason}
          onRefreshReadingContext={async () => {
            const refreshed = await refetchProgress();
            if (!refreshed.data || refreshed.isError) return false;
            const contextUnchanged = refreshed.data.current_chapter === readingProgress?.current_chapter
              && refreshed.data.reader_identity_type === identityType
              && refreshed.data.reader_character_id === readingProgress?.reader_character_id;
            if (!contextUnchanged) return 'changed';
            const freshCharacters = await refetchCharacters();
            return freshCharacters.isError ? false : 'unchanged';
          }}
          isOpen={isChatOpen}
          onClose={() => setIsChatOpen(false)}
        />
      )}
    </main>
  );
}
