import { useIsMutating, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { isAxiosError } from 'axios';
import { apiClient } from '@/shared/api/client';
import type { ReadingProgress } from '@/shared/types';

export const readingProgressKeys = {
  detail: (novelId: string) => ['reading-progress', novelId] as const,
};

export function useReadingProgress(novelId: string, savedOnly = false, enabled = true) {
  return useQuery({
    queryKey: readingProgressKeys.detail(novelId),
    queryFn: ({ signal }) => savedOnly
      ? fetchSavedReadingProgress(novelId, signal)
      : apiClient.get<ReadingProgress>(`/progress/${novelId}`, { signal }).then((response) => response.data),
    enabled: !!novelId && enabled,
    ...(savedOnly && { retry: (count: number, failure: unknown) => {
      if (!isAxiosError(failure) || count >= 2) return false;
      const status = failure.response?.status;
      return status === undefined || status === 429 || status >= 500;
    } }),
  });
}

export function useUpdateReadingProgress(novelId: string) {
  const queryClient = useQueryClient();
  const mutationKey = ['update-reading-progress', novelId] as const;
  const mutation = useMutation({
    mutationKey,
    mutationFn: (currentChapter: number) =>
      apiClient.put(`/progress/${novelId}`, { current_chapter: currentChapter }),
    onSettled: () => queryClient.invalidateQueries({
      queryKey: readingProgressKeys.detail(novelId),
      exact: true,
    }),
  });
  const pendingWrites = useIsMutating({ mutationKey, exact: true });
  return { ...mutation, isPending: pendingWrites > 0 };
}

export function useResetReaderIdentity(novelId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => apiClient.put(`/progress/${novelId}/identity`, {
      identity_type: 'self',
      identity_name: null,
      character_id: null,
    }),
    onSuccess: () => queryClient.refetchQueries({
      queryKey: readingProgressKeys.detail(novelId),
      type: 'active',
    }),
  });
}

export async function fetchReadingProgress(novelId: string) {
  return (await apiClient.get<ReadingProgress>(`/progress/${novelId}`)).data;
}

export async function fetchSavedReadingProgress(novelId: string, signal?: AbortSignal) {
  return (await apiClient.get<ReadingProgress>(`/progress/${novelId}/saved`, { signal, timeout: 5_000 })).data;
}

export async function advanceReadingProgress(novelId: string, currentChapter: number, expectedCurrentChapter?: number) {
  return (await apiClient.post<ReadingProgress>(`/progress/${novelId}/advance`, {
    current_chapter: currentChapter,
    ...(expectedCurrentChapter !== undefined ? { expected_current_chapter: expectedCurrentChapter } : {}),
  })).data;
}
