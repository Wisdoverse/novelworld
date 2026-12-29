import { test, expect, type Locator } from '@playwright/test';
import { installStubs } from './stubs';
import { tabWalk, tabTo, currentFocus, settleAnimations, settleChatPanel } from './helpers';

// Keyboard operability on the critical journey: real Tab focus movement,
// visible focus indicators, Enter/Space activation, and focus containment.

async function expectFocusWithin(dialog: Locator) {
  await expect
    .poll(() => dialog.evaluate((element) => element.contains(element.ownerDocument.activeElement)))
    .toBe(true);
}

test.describe('critical journey — keyboard operability', () => {
  test('login: tab walk, visible focus, Enter submits and lands on the shelf', async ({ page }) => {
    await installStubs(page, { authenticated: false });
    await page.goto('/login');
    const email = page.getByRole('textbox').first();
    await email.fill('reader@example.com');
    await page.getByRole('textbox').nth(1).fill('secret-pass');

    const stops = await tabWalk(page);
    expect(stops.length).toBeGreaterThan(3);
    for (const stop of stops) {
      expect(stop.visibleIndicator, 'no visible focus indicator on ' + stop.tag + ' ' + stop.cls).toBe(true);
    }

    await email.focus();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/shelf/);
    await expect(page.getByText('星海拾遗').first()).toBeVisible();
  });

  test('shelf: novel card opens the reader', async ({ page }) => {
    await installStubs(page);
    await page.goto('/shelf');
    await expect(page.getByText('星海拾遗').first()).toBeVisible();
    const card = page.getByRole('button', { name: /^星海拾遗/ }).first();
    await card.focus();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/\/reader\/novel-1\/1/);
  });

  test('shelf: shared library traps focus, closes with Escape, and restores focus', async ({ page }) => {
    await installStubs(page);
    await page.goto('/shelf');
    const trigger = page.getByRole('button', { name: '打开共享书库' });
    await trigger.focus();
    await page.keyboard.press('Enter');

    const dialog = page.getByRole('dialog', { name: '共享书库' });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole('button', { name: '《星海拾遗》已在书架' })).toBeDisabled();
    await expectFocusWithin(dialog);
    for (let index = 0; index < 8; index += 1) {
      await page.keyboard.press('Tab');
      await expectFocusWithin(dialog);
    }

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(trigger).toBeFocused();

    const remove = page.getByRole('button', { name: '将 星海拾遗 移出书架' });
    await remove.focus();
    await expect(remove).toBeVisible();
    await expect(remove).toBeFocused();
  });

  test('shelf: import dialog traps focus, closes with Escape, and restores focus', async ({ page }) => {
    await installStubs(page);
    await page.goto('/shelf');
    const trigger = page.getByRole('button', { name: '导入小说' });
    await trigger.focus();
    await page.keyboard.press('Enter');

    const dialog = page.getByRole('dialog', { name: '导入小说' });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText(/仍在解析或随后解析失败的内容/)).toBeVisible();
    await expectFocusWithin(dialog);
    for (let index = 0; index < 8; index += 1) {
      await page.keyboard.press('Shift+Tab');
      await expectFocusWithin(dialog);
    }

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(trigger).toBeFocused();
  });

  test('reader: branch choice activates with Space and renders the consequence', async ({ page }) => {
    await installStubs(page);
    await page.goto('/reader/novel-1/1');
    const choice = page.getByRole('button', { name: /收下信/ }).first();
    await choice.focus();
    await page.keyboard.press('Space');
    await expect(page.getByText('旅人收下信，约定黎明出海。').first()).toBeVisible();
    await expect(choice).toHaveAttribute('aria-pressed', 'true');
  });

  test('reader: chat input sends with Enter (SSE stub commits)', async ({ page }) => {
    await installStubs(page);
    await page.goto('/reader/novel-1/1');
    await page.getByRole('button', { name: /角色/ }).first().click();
    await page.getByRole('button', { name: /林晚/ }).first().click();
    const input = page.getByRole('textbox', { name: /对 林晚 说/ });
    await input.fill('你好');
    await input.press('Enter');
    await expect(page.getByText('星光洒在海面上。').first()).toBeVisible();
  });

  test('reader: drawer and non-modal chat have keyboard entry, exit, and restoration', async ({ page }) => {
    await installStubs(page);
    await page.goto('/reader/novel-1/1');
    await expect(page.getByRole('main')).toBeVisible();
    const trigger = page.getByRole('button', { name: '角色', exact: true });
    await tabTo(page, trigger);
    await page.keyboard.press('Enter');
    const drawer = page.getByRole('dialog', { name: '故事角色' });
    await expectFocusWithin(drawer);
    for (const key of ['Tab', 'Shift+Tab']) {
      for (let i = 0; i < 6; i++) {
        await page.keyboard.press(key);
        await expectFocusWithin(drawer);
        await expect.poll(async () => (await currentFocus(page))?.inViewport).toBe(true);
      }
    }
    await page.keyboard.press('Escape');
    await expect(trigger).toBeFocused();
    await page.keyboard.press('Enter');
    await tabTo(page, drawer.getByRole('button', { name: /林晚/ }));
    await page.keyboard.press('Enter');
    const chat = page.getByRole('region', { name: '与 林晚 对话' });
    await expect(drawer).toBeHidden();
    await settleAnimations(page);
    await settleChatPanel(chat);
    await expect(chat.getByRole('button', { name: '关闭聊天' })).toBeFocused();
    const input = chat.getByRole('textbox');
    await tabTo(page, input);
    await tabTo(page, chat.getByRole('button', { name: '收起聊天窗口' }), 'Shift+Tab');
    await page.keyboard.press('Enter');
    await expect(input).toBeHidden();
    await page.keyboard.press('Enter');
    await expect(input).toBeVisible();
    await tabTo(page, input);
    await input.fill('保留这条草稿');
    // Returning to the chapter dismisses the non-modal panel without losing input.
    await tabTo(page, trigger);
    await expect(chat).toBeHidden();
    await page.keyboard.press('Enter');
    await tabTo(page, drawer.getByRole('button', { name: /林晚/ }));
    await page.keyboard.press('Enter');
    await settleAnimations(page);
    await settleChatPanel(chat);
    await tabTo(page, input);
    await expect(input).toHaveValue('保留这条草稿');
    await page.keyboard.press('Escape');
    await expect(chat).toBeHidden();
    await expect(trigger).toBeFocused();
  });

  test('characters: closing chat restores the card trigger', async ({ page }) => {
    await installStubs(page);
    await page.goto('/characters/novel-1');
    await expect(page.getByRole('main')).toBeVisible();
    const trigger = page.getByRole('button', { name: /对话/ }).first();
    await tabTo(page, trigger);
    await page.keyboard.press('Enter');
    const close = page.getByRole('button', { name: '关闭聊天' });
    await expect(close).toBeFocused();
    await settleAnimations(page);
    const input = page.getByRole('textbox', { name: /对 林晚 说/ });
    await tabTo(page, input);
    await input.fill('同一角色的草稿');
    await tabTo(page, close, 'Shift+Tab');
    await page.keyboard.press('Enter');
    await expect(close).toBeHidden();
    await expect(trigger).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(input).toHaveValue('同一角色的草稿');
    await page.keyboard.press('Escape');
    await tabTo(page, page.getByRole('button', { name: /对话/ }).nth(1));
    await page.keyboard.press('Enter');
    await expect(page.getByRole('textbox', { name: /对 老船长 说/ })).toHaveValue('');
  });

  for (const direction of ['Tab', 'Shift+Tab'] as const) {
    test(`narrow reader: every ${direction} stop remains visible with chat open`, async ({ page }) => {
      await installStubs(page);
      await page.setViewportSize({ width: 320, height: 720 });
      await page.goto('/reader/novel-1/1');
      await page.getByRole('button', { name: '角色', exact: true }).click();
      await page.getByRole('dialog').getByRole('button', { name: /林晚/ }).click();
      await settleAnimations(page);
      const chat = page.getByRole('region', { name: '与 林晚 对话' });
      await settleChatPanel(chat);
      await tabTo(page, page.getByRole('button', { name: '角色', exact: true }), direction);
      await expect(chat).toBeHidden();
      const stops = await tabWalk(page);
      expect(stops.length).toBeGreaterThan(3);
      const reverse = await tabWalk(page, 120, 'Shift+Tab');
      expect(reverse.length).toBeGreaterThan(3);
    });
  }

  test('world action form submits from the keyboard', async ({ page }) => {
    await installStubs(page, { openWorld: true });
    await page.goto('/reader/novel-1/1');
    await expect(page.getByText(/的开放世界/).first()).toBeVisible();
    await page.getByRole('button', { name: '自由输入', exact: true }).focus();
    await page.keyboard.press('Enter');
    await page.getByRole('textbox', { name: '你的意图' }).fill('沿山路下行');
    const submit = page.getByRole('button', { name: '执行行动', exact: true });
    await tabTo(page, submit);
    await page.keyboard.press('Space');
    await expect(page.getByRole('log', { name: '旅程时间线' })).toContainText('回合 2');
  });

  test('world action advanced controls submit from the keyboard', async ({ page }) => {
    await installStubs(page, { openWorld: true });
    await page.goto('/reader/novel-1/1');
    await expect(page.getByText(/的开放世界/).first()).toBeVisible();
    await page.locator('summary').filter({ hasText: '调整行动方式与目标' }).click();
    await page.getByRole('combobox', { name: '行动', exact: true }).selectOption('travel');
    await page.getByRole('combobox', { name: '目标', exact: true }).selectOption('loc-2');
    await page.getByRole('textbox', { name: '你的意图' }).fill('沿山路下行');
    const submit = page.getByRole('button', { name: '执行行动', exact: true });
    await tabTo(page, submit);
    await page.keyboard.press('Space');
    // The turn stub commits: the rendered narrative of the transition appears.
    await expect(page.getByRole('log', { name: '旅程时间线' })).toContainText('回合 2');
  });

  test('settings: tab walk stays in the page and every stop has a focus indicator', async ({ page }) => {
    await installStubs(page);
    await page.goto('/settings');
    await expect(page.getByRole('heading', { name: '平台模型设置' })).toBeVisible();
    await expect(page.getByText(/仍在解析或随后解析失败的内容/)).toBeVisible();
    const stops = await tabWalk(page);
    expect(stops.length).toBeGreaterThan(3);
    for (const stop of stops) {
      expect(stop.visibleIndicator, 'no visible focus indicator on ' + stop.tag + ' ' + stop.cls).toBe(true);
    }
  });

  test('player entry form submits from the keyboard', async ({ page }) => {
    await installStubs(page, { entryRequired: true });
    await page.goto('/reader/novel-1/1');
    const name = page.getByRole('textbox', { name: /名字|姓名|角色名/i }).first();
    await name.fill('测试旅人');
    await page.getByRole('textbox', { name: /背景/i }).fill('一个测试角色');
    await page.getByRole('textbox', { name: /能力/i }).fill('阅读');
    const submit = page.getByRole('button', { name: /创建|进入/ }).first();
    await submit.focus();
    await page.keyboard.press('Enter');
    // The form disappears and the world-enter gate appears once the entry is saved.
    await expect(page.getByRole('button', { name: /进入开放世界/ })).toBeVisible();
  });

  test('setup: tab walk and keyboard completion of the first-run form', async ({ page }) => {
    await installStubs(page, { setupNeeded: true });
    await page.goto('/');
    await expect(page.getByText('欢迎使用 NovelWorld').first()).toBeVisible();
    const stops = await tabWalk(page);
    expect(stops.length).toBeGreaterThan(3);
    for (const stop of stops) {
      expect(stop.visibleIndicator, 'no visible focus indicator on ' + stop.tag + ' ' + stop.cls).toBe(true);
    }
    await page.getByRole('textbox', { name: /邮箱/ }).fill('admin@example.com');
    const password = page.getByLabel('密码（至少 8 位）');
    await password.fill('password123');
    await password.focus();
    await page.keyboard.press('Enter');
    // Completion is real: the setup page unmounts and the app boots to home.
    await expect(page.getByText('欢迎使用 NovelWorld')).toBeHidden();
    await expect(page.getByText('开始你的旅程').first()).toBeVisible();
  });
});

// Exercise the retained Chinese UI without changing the application's English default.
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('novelworld.ui.locale', 'zh-CN'));
});
