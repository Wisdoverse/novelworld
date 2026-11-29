import { test, expect } from '@playwright/test';
import { installStubs } from './stubs';
import { OPEN_WORLD, WORLD_TURN_RESULT } from './fixtures';

for (const locale of ['en', 'zh-CN'] as const) test.describe(locale, () => {
  test.beforeEach(async ({ page }) => {
    await page.addInitScript(value => localStorage.setItem('novelworld.ui.locale', value), locale);
  });

test('a durable failed turn unlocks automatically without submitting the action again', async ({ page }, testInfo) => {
  await installStubs(page, { openWorld: true });
  const posts: Array<{ key: string; body: unknown }> = [];
  const reads: string[] = [];
  await page.route('**/api/narrative/*/world/turns', async route => {
    posts.push({ key: route.request().headers()['idempotency-key'], body: route.request().postDataJSON() });
    await route.fulfill({ status: 502, contentType: 'application/json', body: JSON.stringify({ error: { code: 'llm_error', message: 'Upstream model debug detail' } }) });
  });
  await page.route('**/api/narrative/*/world/turns/*', async route => {
    const key = route.request().url().split('/').pop()!;
    reads.push(key);
    await route.fulfill({ contentType: 'application/json', body: JSON.stringify({ turn_id: key, status: 'failed' }) });
  });
  await page.goto('/reader/novel-1/1');
  await page.getByRole('button', { name: locale === 'en' ? 'Write freely' : '自由输入', exact: true }).click();
  await page.getByRole('textbox', { name: locale === 'en' ? 'Your intent' : '你的意图' }).fill('寻找当前场景的线索');
  await page.getByRole('button', { name: locale === 'en' ? 'Execute action' : '执行行动', exact: true }).click();
  await expect(page.getByRole('alert')).toHaveText(locale === 'en'
    ? 'The action failed before it changed your world. You can choose a new action.'
    : '行动未能完成，世界没有因此改变。你可以选择新的行动。');
  await expect(page.getByRole('button', { name: locale === 'en' ? 'Check result' : '继续确认结果' })).toHaveCount(0);
  expect(posts).toHaveLength(1);
  expect(reads.length).toBeGreaterThan(0);
  expect(reads.every(key => key === posts[0].key)).toBe(true);
  expect(await page.evaluate(() => Object.keys(sessionStorage).filter(key => key.startsWith('novelworld:pending-world-turn:')))).toEqual([]);
  await page.getByRole('textbox', { name: locale === 'en' ? 'Your intent' : '你的意图' }).fill('选择下一项行动');
  await expect(page.getByRole('button', { name: locale === 'en' ? 'Execute action' : '执行行动', exact: true })).toBeEnabled();
  expect(posts).toHaveLength(1);
  await page.locator('section[aria-labelledby="living-world-title"]').screenshot({ path: testInfo.outputPath('failed-action-confirmation.png') });
});

for (const rejection of [
  { name: 'validation rejection', status: 422, code: 'validation_error',
    en: 'The request was explicitly rejected. Update your action using the latest world state and try again.',
    zh: '请求已被明确拒绝；请根据最新世界状态修改行动后重试。' },
  { name: 'rate limit', status: 429, code: 'rate_limited',
    en: 'Too many requests. Wait a moment and try again.', zh: '请求过于频繁，请稍后重试。' },
]) test(`a direct ${rejection.name} gives specific localized guidance and unlocks the action form`, async ({ page }) => {
  await installStubs(page, { openWorld: true });
  await page.route('**/api/narrative/*/world/turns', route => route.fulfill({
    status: rejection.status, json: { error: { code: rejection.code, message: 'Raw rejection detail' } },
  }));
  await page.goto('/reader/novel-1/1');
  const intent = page.getByRole('textbox', { name: locale === 'en' ? 'Your intent' : '你的意图' });
  await intent.fill('寻找当前场景的线索');
  await page.getByRole('button', { name: locale === 'en' ? 'Execute action' : '执行行动', exact: true }).click();
  await expect(page.getByRole('alert')).toHaveText(locale === 'en' ? rejection.en : rejection.zh);
  await expect(intent).toBeEnabled();
  await expect(page.getByRole('button', { name: locale === 'en' ? 'Check result' : '继续确认结果' })).toHaveCount(0);
});

test('reload confirms the exact stored key with reads while a missing result remains locked', async ({ page }) => {
  await installStubs(page, { openWorld: true });
  let postedKey = '';
  let posts = 0;
  let failed = false;
  const reads: string[] = [];
  await page.route('**/api/narrative/*/world/turns', async route => {
    posts++;
    postedKey = route.request().headers()['idempotency-key'];
    await route.fulfill({ status: 502, contentType: 'application/json', body: JSON.stringify({ error: { code: 'llm_error', message: 'Upstream model debug detail' } }) });
  });
  await page.route('**/api/narrative/*/world/turns/*', async route => {
    const key = route.request().url().split('/').pop()!;
    reads.push(key);
    await route.fulfill({ status: failed ? 200 : 404, contentType: 'application/json', body: JSON.stringify(failed ? { turn_id: key, status: 'failed' } : { error: { code: 'not_found', message: 'No confirmed result' } }) });
  });
  await page.goto('/reader/novel-1/1');
  await page.getByRole('button', { name: locale === 'en' ? 'Write freely' : '自由输入', exact: true }).click();
  await page.getByRole('textbox', { name: locale === 'en' ? 'Your intent' : '你的意图' }).fill('寻找当前场景的线索');
  await page.getByRole('button', { name: locale === 'en' ? 'Execute action' : '执行行动', exact: true }).click();
  const confirm = page.getByRole('button', { name: locale === 'en' ? 'Check result' : '继续确认结果' });
  await expect(confirm).toBeEnabled();
  const pending = page.getByRole('alert').filter({ has: confirm });
  await expect(pending).toContainText(locale === 'en'
    ? 'This action\'s final result is unconfirmed. The next turn is paused while its saved status is checked automatically, preventing duplicate actions.'
    : '尚未确认这次行动的最终结果，因此暂时不能发起下一回合。正在自动读取保存状态，避免重复行动。');
  await expect(pending).not.toContainText('Upstream model debug detail');
  await expect(page.getByRole('button', { name: locale === 'en' ? 'Execute action' : '执行行动', exact: true })).toBeDisabled();
  await confirm.click();
  await expect.poll(() => reads.length).toBeGreaterThanOrEqual(2);
  expect(posts).toBe(1);
  const original = await page.evaluate(() => Object.entries(sessionStorage).find(([key]) => key.startsWith('novelworld:pending-world-turn:'))?.[1]);
  expect(JSON.parse(original!).idempotencyKey).toBe(postedKey);
  failed = true;
  await page.reload();
  await expect(page.getByRole('alert')).toHaveText(locale === 'en'
    ? 'The action failed before it changed your world. You can choose a new action.'
    : '行动未能完成，世界没有因此改变。你可以选择新的行动。');
  expect(reads.every(key => key === postedKey)).toBe(true);
  expect(posts).toBe(1);
  expect(await page.evaluate(() => Object.keys(sessionStorage).filter(key => key.startsWith('novelworld:pending-world-turn:')))).toEqual([]);
});

test('a terminal POST recovers the exact key after a 404 and reload', async ({ page }) => {
  await page.clock.install();
  await installStubs(page, { openWorld: true });
  const posts: Array<{ key: string; expectedTurn: number }> = [];
  const reads: string[] = [];
  const storageKey = 'novelworld:pending-world-turn:user-1:novel-1';
  const committed = {
    ...OPEN_WORLD,
    session: { ...OPEN_WORLD.session, turn_number: OPEN_WORLD.session.turn_number + 1 },
    world_state: { ...OPEN_WORLD.world_state, updated_at: '2025-01-01T00:00:01Z' },
    journal: [],
  };
  let worldState: 'initial' | 'missing' | 'committed' = 'initial';
  let missingReads = 0;
  const unexpectedWrites: string[] = [];
  await page.route('**/api/narrative/*/world', route => {
    if (route.request().method() === 'POST') {
      unexpectedWrites.push('world started');
      return route.fallback();
    }
    if (worldState === 'missing') {
      missingReads++;
      return route.fulfill({ status: 404, json: { error: { code: 'not_found' } } });
    }
    return route.fulfill({ json: worldState === 'committed' ? committed : OPEN_WORLD });
  });
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (request.method() === 'POST' && (path.endsWith('/narrative/choose') || path.endsWith('/world/source'))) {
      unexpectedWrites.push(path);
    }
  });
  await page.route('**/api/narrative/*/world/turns', async route => {
    const key = route.request().headers()['idempotency-key'];
    posts.push({ key, expectedTurn: route.request().postDataJSON().expected_turn_number });
    worldState = 'missing';
    await route.fulfill({ json: { ...WORLD_TURN_RESULT, turn_id: key, world_state: committed.world_state } });
  });
  await page.route('**/api/narrative/*/world/turns/*', async route => {
    const key = new URL(route.request().url()).pathname.split('/').pop()!;
    reads.push(key);
    await route.fulfill({ json: { turn_id: key, status: 'completed', memory_projection_status: 'saved' } });
  });

  await page.goto('/reader/novel-1/1');
  await page.getByRole('button', { name: locale === 'en' ? 'Write freely' : '自由输入', exact: true }).click();
  await page.getByRole('textbox', { name: locale === 'en' ? 'Your intent' : '你的意图' }).fill('寻找当前场景的线索');
  const execute = page.getByRole('button', { name: locale === 'en' ? 'Execute action' : '执行行动', exact: true });
  await execute.click();

  const confirm = page.getByRole('button', { name: locale === 'en' ? 'Check result' : '继续确认结果' });
  await expect(confirm).toBeEnabled();
  await expect(execute).toBeDisabled();
  await expect.poll(() => reads.length).toBeGreaterThan(0);
  const original = await page.evaluate(key => sessionStorage.getItem(key), storageKey);
  expect(JSON.parse(original!)).toMatchObject({ idempotencyKey: posts[0].key, expectedTurnNumber: posts[0].expectedTurn });

  await page.reload();
  await expect(page.getByText(locale === 'en' ? 'Open world failed to load. New actions are paused.' : '开放世界加载失败，已暂停新的行动。', { exact: true })).toBeVisible();
  await expect(execute).toHaveCount(0);
  await expect(page.locator('#enter-world-title')).toHaveCount(0);
  expect(await page.evaluate(key => sessionStorage.getItem(key), storageKey)).toBe(original);
  const missingReadsBeforeRecovery = missingReads;
  const confirmationReadsBeforeRecovery = reads.length;

  worldState = 'committed';
  await page.clock.fastForward(10_000);
  await expect(page.locator('#living-world-title')).toBeVisible();
  await expect(confirm).toHaveCount(0);
  await expect.poll(() => page.evaluate(key => sessionStorage.getItem(key), storageKey)).toBeNull();
  expect(missingReadsBeforeRecovery).toBeGreaterThan(1);
  expect(reads.length).toBeGreaterThan(confirmationReadsBeforeRecovery);
  expect(unexpectedWrites).toEqual([]);
  expect(reads.every(key => key === posts[0].key)).toBe(true);
  expect(posts).toHaveLength(1);
});

});
