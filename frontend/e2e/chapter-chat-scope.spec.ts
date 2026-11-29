import { expect, test } from '@playwright/test';
import { CHAPTER, CHARACTER_ONE_ID, NOVEL, PROGRESS } from './fixtures';
import { installStubs } from './stubs';

const PARTIAL_CHARACTER = {
  id: CHARACTER_ONE_ID,
  novel_id: NOVEL.id,
  name: '林晚',
  first_appearance_chapter: 1,
  chapter_chat_through: 1,
};

test('partial chat marker preserves scoped history and expected context in both entry points', async ({ page }) => {
  await installStubs(page);
  const historyRequests: URL[] = [];
  const sends: Array<{ body: Record<string, unknown>; key?: string }> = [];

  await page.route('**/api/progress/novel-1', route => route.fulfill({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify(PROGRESS),
  }));
  await page.route('**/api/novels/novel-1/characters*', route => route.fulfill({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify([PARTIAL_CHARACTER]),
  }));
  await page.route('**/api/chat/*/history*', route => {
    historyRequests.push(new URL(route.request().url()));
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({
      messages: [{
        id: `saved-${historyRequests.length}`,
        role: 'character',
        content: 'Saved chapter one reply',
        character_id: CHARACTER_ONE_ID,
        chapter_context: 1,
        created_at: '2026-10-01T00:00:00Z',
      }],
      count: 1,
    }) });
  });
  await page.route('**/api/chat/*/stream', route => {
    sends.push({
      body: route.request().postDataJSON() as Record<string, unknown>,
      key: route.request().headers()['idempotency-key'],
    });
    const turnId = route.request().headers()['idempotency-key'];
    return route.fulfill({ status: 200, contentType: 'text/event-stream', body:
      `event: delta\ndata: {"content":"A saved reply"}\n\n`
      + `event: done\ndata: {"turn_id":"${turnId}","committed":true,"replayed":false}\n\n`,
    });
  });

  await page.goto('/characters/novel-1');
  await page.getByRole('button', { name: 'Chat' }).first().click();
  const charactersPanel = page.getByRole('region');
  await expect.poll(() => historyRequests.length).toBeGreaterThan(0);
  await expect(charactersPanel.getByText('Saved chapter one reply')).toBeVisible();
  const input = charactersPanel.getByRole('textbox', { name: 'Say to 林晚…' });
  await input.fill('A question from chapter one');
  await input.press('Enter');
  await expect(charactersPanel.getByRole('log')).toContainText('A saved reply');
  expect(sends).toHaveLength(1);
  expect(sends[0].body.expected_chapter).toBe(1);
  expect(sends[0].body.expected_reader_character_id).toBeUndefined();
  expect(sends[0].body.current_chapter).toBe(1);
  expect(historyRequests[0].searchParams.get('expected_chapter')).toBe('1');
  expect(historyRequests[0].searchParams.get('expected_reader_character_id')).toBeNull();

  await page.getByLabel('Language').selectOption('zh-CN');
  await page.goto('/reader/novel-1/1');
  await page.getByRole('button', { name: /Characters|角色/ }).first().click();
  await page.getByRole('button', { name: '林晚' }).first().click();
  const readerPanel = page.getByRole('region');
  await expect(readerPanel.getByText('Saved chapter one reply')).toBeVisible();
  expect(historyRequests[historyRequests.length - 1]?.searchParams.get('expected_chapter')).toBe('1');
  expect(historyRequests[historyRequests.length - 1]?.searchParams.get('expected_reader_character_id')).toBeNull();
  await expect(readerPanel.getByRole('textbox', { name: /对 林晚 说/ })).toBeEnabled();
});

test('stale partial markers stay readable, adopted identity scopes history, and full legacy data can send', async ({ page }) => {
  await installStubs(page);
  const progress = { ...PROGRESS, current_chapter: 2 };
  let persona: Record<string, unknown> = {
    id: CHARACTER_ONE_ID,
    novel_id: NOVEL.id,
    name: '林晚',
    first_appearance_chapter: 1,
    chapter_chat_through: 1,
  };
  const historyRequests: URL[] = [];
  const characterRequests: URL[] = [];
  const sends: Array<Record<string, unknown>> = [];

  await page.route('**/api/progress/novel-1', route => route.fulfill({
    status: 200, contentType: 'application/json',
    body: JSON.stringify(progress),
  }));
  await page.route('**/api/novels/novel-1/characters*', route => {
    characterRequests.push(new URL(route.request().url()));
    return route.fulfill({
      status: 200, contentType: 'application/json', body: JSON.stringify([persona]),
    });
  });
  await page.route('**/api/chat/*/history*', route => {
    const requestUrl = new URL(route.request().url());
    historyRequests.push(requestUrl);
    const identityId = requestUrl.searchParams.get('expected_reader_character_id');
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({
      messages: [{
        id: `scope-${identityId ?? 'self'}`,
        role: 'character',
        content: identityId ? 'Adopted identity history' : 'Self history through chapter two',
        character_id: CHARACTER_ONE_ID,
        chapter_context: 2,
        created_at: '2026-10-01T00:00:00Z',
      }],
    }) });
  });
  await page.route('**/api/chat/*/stream', route => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    sends.push(body);
    const turnId = route.request().headers()['idempotency-key'];
    return route.fulfill({ status: 200, contentType: 'text/event-stream', body:
      `event: delta\ndata: {"content":"Full persona reply"}\n\n`
      + `event: done\ndata: {"turn_id":"${turnId}","committed":true,"replayed":false}\n\n`,
    });
  });

  await page.goto('/characters/novel-1');
  await page.getByRole('button', { name: 'Chat' }).first().click();
  const stalePanel = page.getByRole('region', { name: 'Chat with 林晚' });
  await expect(stalePanel.getByText('Self history through chapter two')).toBeVisible();
  await expect(stalePanel.getByRole('textbox')).toBeDisabled();
  await expect(stalePanel).toContainText('Read further in the story');
  expect(sends).toHaveLength(0);

  Object.assign(progress, {
    reader_identity_type: 'character',
    reader_identity: '林晚',
    reader_character_id: CHARACTER_ONE_ID,
  });
  persona = {
    id: CHARACTER_ONE_ID,
    novel_id: NOVEL.id,
    name: '林晚',
    first_appearance_chapter: 1,
  };
  await page.reload();
  await page.getByRole('button', { name: 'Chat' }).first().click();
  const adoptedPanel = page.getByRole('region', { name: 'Chat with 林晚' });
  await expect(adoptedPanel.getByText('Adopted identity history')).toBeVisible();
  await expect(adoptedPanel.getByRole('textbox')).toBeDisabled();
  await expect(adoptedPanel).toContainText('Switch to self mode');
  expect(historyRequests[historyRequests.length - 1]?.searchParams.get('expected_reader_character_id')).toBe(CHARACTER_ONE_ID);
  expect(characterRequests[characterRequests.length - 1]?.searchParams.get('chapter_chat')).toBe('true');
  expect(sends).toHaveLength(0);

  Object.assign(progress, {
    current_chapter: 5,
    reader_identity_type: 'self',
    reader_identity: null,
    reader_character_id: null,
  });
  persona = {
    id: CHARACTER_ONE_ID,
    novel_id: NOVEL.id,
    name: '林晚',
    aliases: ['晚晚'],
    role: 'protagonist',
    description: '北塔的守灯人。',
    personality: '谨慎',
    background: '自幼守塔。',
    speaking_style: '简短而坚定',
    appearance: '灰袍',
    avatar_status: 'ready',
    first_appearance_chapter: 1,
    persona_source_chapter_high_water: 5,
  };
  await page.reload();
  await page.getByRole('button', { name: 'Chat' }).first().click();
  const fullPanel = page.getByRole('region', { name: 'Chat with 林晚' });
  await expect(fullPanel.getByRole('textbox')).toBeEnabled();
  await fullPanel.getByRole('textbox').fill('A full context question');
  await fullPanel.getByRole('textbox').press('Enter');
  await expect(fullPanel.getByRole('log')).toContainText('Full persona reply');
  expect(sends).toHaveLength(1);
  expect(sends[0].expected_chapter).toBe(5);
  expect(sends[0].expected_reader_character_id).toBeUndefined();
  expect(historyRequests[historyRequests.length - 1]?.searchParams.get('expected_reader_character_id')).toBeNull();
  expect(characterRequests[characterRequests.length - 1]?.searchParams.get('chapter_chat')).toBe('true');
});

for (const firstAppearance of [1, 2]) {
  test(`a stale chat with a chapter ${firstAppearance} character follows a rewind without saving progress`, async ({ page }) => {
    await installStubs(page);
    let savedChapter = 3;
    const progressWrites: number[] = [];
    let releaseCharacters!: () => void;
    const deferredCharacters = new Promise<void>(resolve => { releaseCharacters = resolve; });

    await page.route('**/api/novels/novel-1/chapters/*', route => route.fulfill({
      json: { ...CHAPTER, is_key_node: false },
    }));
    await page.route('**/api/progress/novel-1', route => {
      if (route.request().method() === 'PUT') {
        savedChapter = route.request().postDataJSON().current_chapter;
        progressWrites.push(savedChapter);
      }
      return route.fulfill({ json: { ...PROGRESS, current_chapter: savedChapter } });
    });
    await page.route('**/api/novels/novel-1/characters*', async route => {
      const chapter = savedChapter;
      if (chapter === 1) await deferredCharacters;
      const visible = chapter >= firstAppearance;
      return route.fulfill({ json: visible ? [{
        ...PARTIAL_CHARACTER, first_appearance_chapter: firstAppearance, chapter_chat_through: chapter,
      }] : [] });
    });
    await page.route('**/api/chat/*/history*', route => {
      const chapter = Number(new URL(route.request().url()).searchParams.get('expected_chapter'));
      return route.fulfill({ json: { messages: [{
        id: `saved-${chapter}`,
        role: 'character',
        content: `Saved chapter ${chapter} reply`,
        character_id: CHARACTER_ONE_ID,
        chapter_context: chapter,
        created_at: '2026-10-01T00:00:00Z',
      }] } });
    });
    await page.route('**/api/chat/*/stream', route => route.fulfill({
      status: firstAppearance === 1 ? 409 : 404,
      json: { error: { code: firstAppearance === 1 ? 'reading_context_changed' : 'not_found' } },
    }));

    await page.goto('/reader/novel-1/3');
    await page.getByRole('button', { name: 'Characters' }).first().click();
    await page.getByRole('button', { name: '林晚' }).click();
    const panel = page.getByRole('region', { name: 'Chat with 林晚' });
    await expect(panel.getByText('Saved chapter 3 reply')).toBeVisible();
    expect(progressWrites).toEqual([]);

    savedChapter = 1;
    await panel.getByRole('textbox').fill('A question from the stale tab');
    try {
      await panel.getByRole('textbox').press('Enter');
      await expect(page).toHaveURL(/\/reader\/novel-1\/1$/);
      await expect(page.getByText('Saved chapter 3 reply')).toHaveCount(0);
      expect(progressWrites).toEqual([]);
    } finally {
      releaseCharacters();
    }

    if (firstAppearance === 1) {
      await expect(panel.getByText('Saved chapter 1 reply')).toBeVisible();
      await expect(panel.getByRole('textbox')).toBeEnabled();
      await panel.getByRole('button', { name: 'Close chat' }).click();
    } else {
      await expect(panel).toHaveCount(0);
    }
    expect(progressWrites).toEqual([]);
    await page.getByRole('button', { name: 'Next chapter' }).click();
    await expect(page).toHaveURL(/\/reader\/novel-1\/2$/);
    await expect.poll(() => progressWrites).toEqual([2]);
  });
}
