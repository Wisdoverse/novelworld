import { describe, expect, it } from 'vitest';
import { getReaderIdentityScope, isReaderCharacterId, readerCharacterIdFromScope } from './readerIdentityScope';

describe('getReaderIdentityScope', () => {
  it('uses only durable character identity provenance', () => {
    expect(getReaderIdentityScope({
      reader_identity_type: 'character',
      reader_character_id: 'character-a',
    })).toBe('character:character-a');
  });

  it('fails closed when a character identity has no character id', () => {
    expect(getReaderIdentityScope({
      reader_identity_type: 'character',
      reader_character_id: undefined,
    })).toBe('unresolved');
  });

  it('keeps self mode distinct', () => {
    expect(getReaderIdentityScope({
      reader_identity_type: 'self',
      reader_character_id: undefined,
    })).toBe('self');
  });
});

describe('reader character scope binding', () => {
  it('accepts any canonical hyphenated UUID and derives it from the scope', () => {
    const id = '00000000-0000-0000-0000-000000000000';
    expect(isReaderCharacterId(id)).toBe(true);
    expect(readerCharacterIdFromScope(`character:${id}`)).toBe(id);
  });

  it('rejects malformed or differently bound scopes', () => {
    expect(readerCharacterIdFromScope('character:not-a-uuid')).toBeUndefined();
    expect(readerCharacterIdFromScope('character:00000000000000000000000000000000')).toBeUndefined();
    expect(readerCharacterIdFromScope('self')).toBeUndefined();
  });
});
