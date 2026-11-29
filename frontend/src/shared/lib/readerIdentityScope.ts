import type { ReadingProgress } from '@/shared/types';

const READER_CHARACTER_UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function isReaderCharacterId(value: unknown): value is string {
  return typeof value === 'string' && READER_CHARACTER_UUID.test(value);
}

export function readerCharacterIdFromScope(scope: string): string | undefined {
  if (!scope.startsWith('character:')) return undefined;
  const candidate = scope.slice('character:'.length);
  return isReaderCharacterId(candidate) ? candidate : undefined;
}

export function getReaderIdentityScope(
  progress?: Pick<ReadingProgress, 'reader_identity_type' | 'reader_character_id'>,
) {
  if (progress?.reader_identity_type === 'self') return 'self';
  if (progress?.reader_identity_type === 'character' && progress.reader_character_id) {
    return `character:${progress.reader_character_id}`;
  }
  return 'unresolved';
}
