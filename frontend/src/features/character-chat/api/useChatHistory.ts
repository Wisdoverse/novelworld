import { useQuery } from '@tanstack/react-query';

import { apiClient } from '@/shared/api/client';
import { readerCharacterIdFromScope } from '@/shared/lib/readerIdentityScope';
import type { ChatMessage } from '@/shared/types';

interface ChatHistoryResponse {
  messages: ChatMessage[];
}

export function useChatHistory(
  characterId: string,
  currentChapter: number,
  readerIdentityScope: string,
  enabled: boolean,
) {
  const expectedReaderCharacterId = readerIdentityScope === 'self'
    ? undefined
    : readerCharacterIdFromScope(readerIdentityScope);
  const identityIsBound = readerIdentityScope === 'self' || expectedReaderCharacterId !== undefined;

  return useQuery({
    queryKey: ['chat-history', characterId, currentChapter, readerIdentityScope, expectedReaderCharacterId],
    queryFn: () => apiClient
      .get<ChatHistoryResponse>(`/chat/${characterId}/history`, {
        params: {
          limit: 50,
          offset: 0,
          expected_chapter: currentChapter,
          ...(expectedReaderCharacterId ? { expected_reader_character_id: expectedReaderCharacterId } : {}),
        },
      })
      .then(response => response.data.messages.slice().reverse()),
    enabled: enabled
      && !!characterId
      && currentChapter >= 1
      && readerIdentityScope !== 'unresolved'
      && identityIsBound,
    retry: false,
    staleTime: Infinity,
  });
}
