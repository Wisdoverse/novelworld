import { setLocale } from '@/shared/lib/i18n';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AxiosError, type AxiosResponse } from 'axios';
import { toast } from 'sonner';
import { ShelfPage } from './ShelfPage';

const mocks = vi.hoisted(() => ({
  novels: [] as Array<Record<string, unknown>>,
  novelsError: false,
  novelsCachedOnError: false,
  catalog: [] as Array<Record<string, unknown>>,
  catalogError: false,
  catalogCachedOnError: false,
  refetchNovels: vi.fn(),
  refetchCatalog: vi.fn(),
  retryNovel: vi.fn(),
  attachNovel: vi.fn(),
  navigate: vi.fn(),
}));

vi.mock('react-router-dom', () => ({
  useNavigate: () => mocks.navigate,
}));

vi.mock('@/entities/novel', () => ({
  useNovels: () => ({
    data: mocks.novelsError && !mocks.novelsCachedOnError ? undefined : mocks.novels,
    isLoading: false,
    isError: mocks.novelsError,
    refetch: mocks.refetchNovels,
  }),
  useNovelCatalog: () => ({
    data: mocks.catalogError && !mocks.catalogCachedOnError ? undefined : mocks.catalog,
    isLoading: false,
    isError: mocks.catalogError,
    refetch: mocks.refetchCatalog,
  }),
  useDeleteNovel: () => ({ mutateAsync: vi.fn() }),
  useRetryNovel: () => ({ mutate: mocks.retryNovel, isPending: false, variables: undefined }),
  useAttachNovel: () => ({ mutateAsync: mocks.attachNovel, isPending: false, variables: undefined }),
}));

vi.mock('@/features/auth', () => ({
  useAuthStore: (selector: (state: { user: { id: string } }) => unknown) => (
    selector({ user: { id: 'user' } })
  ),
}));

vi.mock('@/features/novel-import', () => ({
  NovelImportModal: () => <div role="dialog" aria-label="导入小说" />,
}));

vi.mock('@/features/novel-world-series', () => ({
  WorldSeriesDialog: ({ novel }: { novel: { title: string } }) => (
    <div role="dialog" aria-label={`系列设置：${novel.title}`} />
  ),
}));

vi.mock('sonner', () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

describe('ShelfPage contracts', () => {
  beforeEach(() => {
    mocks.novels = [];
    mocks.novelsError = false;
    mocks.novelsCachedOnError = false;
    mocks.catalog = [];
    mocks.catalogError = false;
    mocks.catalogCachedOnError = false;
    mocks.refetchNovels.mockReset();
    mocks.refetchCatalog.mockReset();
    mocks.retryNovel.mockReset();
    mocks.attachNovel.mockReset();
    mocks.navigate.mockReset();
    vi.mocked(toast.error).mockReset();
  });

  it('distinguishes a shelf query failure from an empty shelf and offers retry', () => {
    mocks.novelsError = true;
    render(<ShelfPage />);

    expect(screen.getByRole('heading', { name: '暂时无法加载书架' })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: '书架还是空的' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(mocks.refetchNovels).toHaveBeenCalledOnce();
  });

  it('keeps cached shelf data visible when a background refresh fails', () => {
    mocks.novels = [{
      id: 'novel',
      title: '故事',
      status: 'ready',
      total_chapters: 2,
      updated_at: '2026-01-01T00:00:00Z',
    }];
    mocks.novelsError = true;
    mocks.novelsCachedOnError = true;
    render(<ShelfPage />);

    expect(screen.getByRole('button', { name: '将 故事 移出书架' })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: '暂时无法加载书架' })).toBeNull();
  });

  it('traps shared-library focus, closes with Escape, and restores the opener', async () => {
    render(<ShelfPage />);

    const opener = screen.getByRole('button', { name: '打开共享书库' });
    opener.focus();
    fireEvent.click(opener);
    const dialog = await screen.findByRole('dialog', { name: '共享书库' });
    const initialControl = screen.getByRole('button', { name: '忠实原著' });
    await waitFor(() => expect(document.activeElement).toBe(initialControl));

    opener.focus();
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));

    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '共享书库' })).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(opener));
  });

  it.each([false, true])('shows shelf membership by ID with duplicate titles = %s', async (sameTitle) => {
    const title = sameTitle ? '已加入' : '新书';
    mocks.novels = [{
      id: 'mine', title: '已加入', status: 'ready', total_chapters: 2,
      updated_at: '2026-01-01T00:00:00Z',
    }];
    const catalog = [
      mocks.novels[0],
      { id: 'other', title, status: 'ready', total_chapters: 3 },
    ];
    mocks.catalog = sameTitle ? [...catalog].reverse() : catalog;
    render(<ShelfPage />);
    fireEvent.click(screen.getByRole('button', { name: '打开共享书库' }));
    const saved = screen.getByRole('button', { name: '《已加入》已在书架' });
    const add = screen.getByRole('button', { name: `将《${title}》加入书架` });
    expect(screen.getAllByRole('button', { name: /已在书架|加入书架/ }))
      .toEqual(sameTitle ? [add, saved] : [saved, add]);
    expect(saved.hasAttribute('disabled')).toBe(true);
    fireEvent.click(saved);
    expect(mocks.attachNovel).not.toHaveBeenCalled();
    expect(add.hasAttribute('disabled')).toBe(false);
    fireEvent.click(add);
    await waitFor(() => expect(mocks.attachNovel).toHaveBeenCalledExactlyOnceWith({
      novelId: 'other', deviationMode: 'canon',
    }));
  });

  it('keeps the remove action visible and keyboard reachable on a ready novel', () => {
    mocks.novels = [{
      id: 'novel',
      title: '故事',
      status: 'ready',
      total_chapters: 2,
      updated_at: '2026-01-01T00:00:00Z',
    }];
    render(<ShelfPage />);

    const remove = screen.getByRole('button', { name: '将 故事 移出书架' });
    expect(remove.hasAttribute('disabled')).toBe(false);
    expect(remove.className).not.toContain('opacity-0');
  });

  it('opens shared-series management from a ready book card', () => {
    mocks.novels = [{
      id: 'novel', title: '故事', status: 'ready', total_chapters: 2,
      updated_at: '2026-01-01T00:00:00Z',
    }];
    render(<ShelfPage />);

    fireEvent.click(screen.getByRole('button', { name: '系列管理' }));
    expect(screen.getByRole('dialog', { name: '系列设置：故事' })).toBeTruthy();
    expect(mocks.navigate).not.toHaveBeenCalled();
  });

});

const failedNovel = {
  id: 'failed',
  title: 'Source',
  status: 'error',
  total_chapters: 0,
  updated_at: '2026-01-01T00:00:00Z',
};

const recoveryCases = [
  [
    "The retained source file is missing; re-upload the source", "import",
    "The original file is unavailable. Import the novel again.",
    "原始文件已不可用，请重新导入小说。",
  ],
  [
    "No parsed chapters are available; re-upload the source", "import",
    "No chapter content is available. Import the original file again.",
    "没有可用的章节内容，请重新导入原始文件。",
  ],
  [
    "The retained source file cannot be parsed; re-upload the source", "import",
    "The original file could not be parsed. Check the file and import it again.",
    "原始文件无法解析，请检查文件后重新导入。",
  ],
  [
    "Import provider budget exhausted; re-upload the source", "import",
    "Retry limit reached. Import the original file again.",
    "重试次数已用尽，请重新导入原始文件。",
  ],
  [
    "Import exceeded the processing budget; re-upload a shorter source", "import",
    "This parsing run reached its processing limit. Import a shorter file.",
    "本次解析已达到处理上限，请重新导入较短的文件。",
  ],
  [
    "AI response reached its output limit; import a shorter source", "import",
    "The model response reached its length limit. Shorten or split the source text and import it again.",
    "模型回复达到长度上限，请缩短或拆分原文后重新导入。",
  ],
  [
    "AI provider balance is unavailable; contact the site administrator before retrying", "retry",
    "The model service has insufficient funds. Ask the site administrator to resolve it, then retry.",
    "模型服务余额不足，请联系站点管理员处理后重试。",
  ],
  [
    "AI provider balance is unavailable; contact the site administrator, then re-upload the source", "import",
    "The model service has insufficient funds and the retry limit was reached. Ask the site administrator to resolve it, then import again.",
    "模型服务余额不足且重试次数已用尽，请联系站点管理员处理后重新导入原始文件。",
  ],
  [
    "AI provider rejected the request; contact the site administrator before retrying", "retry",
    "The model service rejected the request. Ask the site administrator to resolve it, then retry.",
    "模型服务拒绝了请求，请联系站点管理员处理后重试。",
  ],
  [
    "AI provider rejected the request; contact the site administrator, then re-upload the source", "import",
    "The model service rejected the request and the retry limit was reached. Ask the site administrator to resolve it, then import again.",
    "模型服务拒绝了请求且重试次数已用尽，请联系站点管理员处理后重新导入原始文件。",
  ],
  [
    "Source storage is unavailable; retry the import", "retry",
    "File storage is unavailable. Retry parsing later.",
    "文件存储暂时不可用，请稍后重试解析。",
  ],
  [
    "Import processing failed; retry the import", "retry",
    "No specific reason was recorded. You can retry parsing.",
    "具体原因未记录，可以重试解析。",
  ],
  [
    "Previous import failed; retry or re-upload the source", "retry",
    "No specific reason was recorded. Retry parsing; if it fails again, import the original file again.",
    "具体原因未记录，可以重试解析；若仍失败，请重新导入原始文件。",
  ],
  [
    "Chapter boundary analysis did not finish; retry the import", "retry",
    "Chapter boundary analysis is incomplete. You can retry parsing.",
    "章节边界分析未完成，可以重试解析。",
  ],
  [
    "Character analysis did not finish; retry the import", "retry",
    "Character analysis is incomplete. You can retry parsing.",
    "角色分析未完成，可以重试解析。",
  ],
  [
    "Story model analysis did not finish; retry the import", "retry",
    "Story model analysis is incomplete. You can retry parsing.",
    "故事模型分析未完成，可以重试解析。",
  ],
  [
    "AI request for story model analysis failed; retry the import", "retry",
    "Story model analysis request failed. You can retry parsing.",
    "故事模型分析请求失败，可以重试解析。",
  ],
  [
    "AI story model response could not be validated; retry the import", "retry",
    "Story model analysis could not be validated. You can retry parsing.",
    "故事模型分析结果无法验证，可以重试解析。",
  ],
  [
    "AI story model response could not be validated; re-upload the source", "import",
    "Story model analysis could not be validated and the retry limit was reached. Import the original file again.",
    "故事模型分析结果无法验证，重试次数已用尽，请重新导入原始文件。",
  ],
  [
    "Story model checkpoint could not be saved; retry the import", "retry",
    "Story model analysis progress could not be saved. You can retry parsing.",
    "故事模型分析进度未能保存，可以重试解析。",
  ],
  [
    "token=private-secret", "retry",
    "No specific reason was recorded. Try parsing again; if retries are exhausted, import the original file again.",
    "具体原因未记录，可以尝试重试解析；若重试次数已用尽，请重新导入原始文件。",
  ],
] as const;

const retryErrors = [
  [
    "No parsed chapters are available; re-upload the source", 409,
    "No chapter content is available. Import the original file again.",
    "没有可用的章节内容，请重新导入原始文件。",
  ],
  [
    "Import provider budget exhausted; re-upload the source", 409,
    "Retry limit reached. Import the original file again.",
    "重试次数已用尽，请重新导入原始文件。",
  ],
  [
    "Only failed imports can be retried", 409,
    "This novel does not currently need parsing retried.",
    "这本小说当前不需要重试解析。",
  ],
  [
    "Novel cannot be retried", 409,
    "Cannot retry further. Refresh the shelf; if it still fails, import the original file again.",
    "无法继续重试，请刷新书架；若仍失败，请重新导入原始文件。",
  ],
  [
    "Import cannot be retried", 409,
    "Cannot retry further. Refresh the shelf; if it still fails, import the original file again.",
    "无法继续重试，请刷新书架；若仍失败，请重新导入原始文件。",
  ],
  [
    "Novel import capacity is busy; retry the request", 503,
    "Parsing is busy. Try again later.",
    "解析任务繁忙，请稍后重试。",
  ],
  [
    "Novel exceeds the supported processing budget", 422,
    "Content exceeds the processing limit. Import a shorter file.",
    "内容超出处理上限，请导入较短的文件。",
  ],
  [
    "private provider response", 409,
    "Retry failed. Try again later.",
    "重试失败，请稍后再试。",
  ],
] as const;

describe.each([
  { locale: 'en', prefix: 'Parsing failed: ', import: 'Import the file again', retry: 'Retry parsing' },
  { locale: 'zh-CN', prefix: '解析失败：', import: '重新导入文件', retry: '重试解析' },
] as const)('ShelfPage recovery in $locale', (labels) => {
  beforeEach(() => {
    setLocale(labels.locale);
    mocks.novelsError = false;
    mocks.retryNovel.mockReset();
    vi.mocked(toast.error).mockReset();
  });

  it.each(recoveryCases)('routes %s to %s', (message, action, en, zh) => {
    mocks.novels = [{ ...failedNovel, parse_error: message }];
    render(<ShelfPage />);

    expect(screen.getByRole('alert').textContent).toBe(labels.prefix + (labels.locale === 'en' ? en : zh));
    if (message === 'token=private-secret') {
      expect(document.body.textContent).not.toContain('private-secret');
    }
    fireEvent.click(screen.getByRole('button', { name: labels[action] }));

    if (action === 'import') {
      expect(screen.getByRole('dialog', { name: '导入小说' })).toBeTruthy();
      expect(mocks.retryNovel).not.toHaveBeenCalled();
    } else {
      expect(mocks.retryNovel).toHaveBeenCalledExactlyOnceWith(failedNovel.id, expect.objectContaining({
        onSuccess: expect.any(Function),
        onError: expect.any(Function),
      }));
      expect(screen.queryByRole('dialog')).toBeNull();
    }
  });

  it.each(retryErrors)('translates the retry response %s', (message, status, en, zh) => {
    mocks.novels = [failedNovel];
    mocks.retryNovel.mockImplementationOnce((_id, { onError }) => {
      onError(new AxiosError('Retry failed', 'ERR_BAD_RESPONSE', undefined, undefined, {
        status, data: { error: message },
      } as AxiosResponse));
    });
    render(<ShelfPage />);

    fireEvent.click(screen.getByRole('button', { name: labels.retry }));
    expect(toast.error).toHaveBeenCalledExactlyOnceWith(labels.locale === 'en' ? en : zh);
  });
});

// This suite retains the Simplified Chinese journey; the recovery matrix sets each locale explicitly.
beforeEach(() => setLocale('zh-CN'));
