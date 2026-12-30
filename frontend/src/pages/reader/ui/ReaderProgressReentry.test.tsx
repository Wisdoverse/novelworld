import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Link, MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { apiClient } from '@/shared/api/client';
import { queryClient } from '@/shared/api/queryClient';
import { setLocale } from '@/shared/lib/i18n';
import { ReaderPage } from './ReaderPage';

function RoutePath() {
  return <output aria-label="Path">{useLocation().pathname}</output>;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it.each(['active reentry', 'invalid chapter reentry', 'inactive settlement', 'failed refresh', 'explicit Previous', 'independent novel'])('%s keeps saved progress', async timing => {
  setLocale('en');
  const activeReentry = timing === 'active reentry' || timing === 'invalid chapter reentry';
  const entryPath = timing === 'invalid chapter reentry' ? '/reader/novel/0' : '/reader/novel';
  const client = new QueryClient({ defaultOptions: queryClient.getDefaultOptions() });
  let current = 1;
  const writes: number[] = [];
  const reads: number[] = [];
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  let releaseRefresh!: () => void;
  const heldRefresh = new Promise<void>(resolve => { releaseRefresh = resolve; });
  let failRefresh = timing === 'failed refresh';
  const progress = () => ({
    novel_id: 'novel', user_id: 'user', current_chapter: current, reader_identity_type: 'self',
  });
  vi.spyOn(apiClient, 'get').mockImplementation(async path => {
    if (path === '/progress/novel') {
      reads.push(current);
      if (current === 2 && activeReentry) await heldRefresh;
      if (current === 2 && failRefresh) throw new Error('Refresh failed');
      return { data: progress() };
    }
    if (path === '/progress/other') return { data: { ...progress(), novel_id: 'other', current_chapter: 1 } };
    if (path === '/novels/novel' || path === '/novels/other') {
      return { data: { id: 'novel', title: 'Novel', total_chapters: 3 } };
    }
    const chapter = path.match(/\/chapters\/(\d+)$/)?.[1];
    if (chapter) {
      return { data: {
        id: 'chapter-' + chapter, chapter_number: Number(chapter),
        title: 'Chapter ' + chapter, content: 'Reading chapter ' + chapter, is_key_node: false,
      } };
    }
    return { data: path.includes('/characters') ? [] : null };
  });
  vi.spyOn(apiClient, 'put').mockImplementation(async (path, body) => {
    expect(path).toBe('/progress/novel');
    const chapter = (body as { current_chapter: number }).current_chapter;
    writes.push(chapter);
    if (chapter === 2) await held;
    current = chapter;
    return { data: progress() };
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/reader/novel/1']}>
        <RoutePath />
        <Routes>
          <Route path="/reader/:novelId/:chapterNum?" element={<ReaderPage />} />
          <Route path="/shelf" element={<Link to={timing === 'independent novel' ? '/reader/other' : entryPath}>Open book</Link>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
  const settle = async () => {
    await act(async () => release());
    await waitFor(() => expect(client.isMutating()).toBe(0));
  };
  const path = () => screen.getByLabelText('Path').textContent;
  try {
    const next = await screen.findByRole('button', { name: /^(Next chapter|Continue the journey)$/ });
    await waitFor(() => expect(next).toHaveProperty('disabled', false));
    fireEvent.click(next);
    await waitFor(() => expect(writes).toEqual([2]));
    if (timing === 'explicit Previous') await settle();
    fireEvent.click(await screen.findByRole('button', { name: 'Shelf' }));
    const reopen = await screen.findByRole('link', { name: 'Open book' });
    if (timing === 'inactive settlement' || timing === 'failed refresh') await settle();
    fireEvent.click(reopen);
    if (timing === 'independent novel') {
      await waitFor(() => expect(path()).toBe('/reader/other/1'));
      expect(client.isMutating()).toBe(1);
      expect(writes).toEqual([2]);
      await settle();
      expect({ current, writes }).toEqual({ current: 2, writes: [2] });
      return;
    }
    await waitFor(() => expect(path()).toMatch(/^\/reader\/novel(?:\/\d+)?$/));
    if (activeReentry) {
      expect(path()).toBe(entryPath);
      expect(reads).toEqual([1]);
      await act(async () => release());
      await waitFor(() => expect(reads).toEqual([1, 2]));
      expect(path()).toBe(entryPath);
      expect(writes).toEqual([2]);
      await act(async () => releaseRefresh());
      await waitFor(() => expect(client.isMutating()).toBe(0));
    }
    if (timing === 'failed refresh') {
      const retry = await screen.findByRole('button', { name: 'Retry' }, { timeout: 3000 });
      expect(path()).toBe(entryPath);
      expect(writes).toEqual([2]);
      failRefresh = false;
      fireEvent.click(retry);
    }
    await waitFor(() => {
      expect({ path: path(), writes, current }).toEqual({ path: '/reader/novel/2', writes: [2], current: 2 });
    });
    expect(reads).toContain(2);
    if (timing === 'explicit Previous') {
      const previous = await screen.findByRole('button', { name: 'Previous chapter' });
      await waitFor(() => expect(previous).toHaveProperty('disabled', false));
      fireEvent.click(previous);
      await waitFor(() => expect({ path: path(), writes, current }).toEqual({
        path: '/reader/novel/1', writes: [2, 1], current: 1,
      }));
    }
  } finally {
    release();
    releaseRefresh();
    cleanup();
    client.clear();
  }
});
