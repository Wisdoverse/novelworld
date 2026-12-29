import { setLocale } from '@/shared/lib/i18n';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AxiosError } from 'axios';
import type { GameRuleTemplate } from '@/shared/types';
import { PlayerEntryForm } from './PlayerEntryForm';

const template: GameRuleTemplate = {
  novel_id: 'novel',
  canon_model_version: 3,
  schema_version: 1,
  prompt_version: 'game-rules-v1',
  minimum_score: 8,
  maximum_score: 12,
  point_budget: 20,
  attributes: [
    { key: 'qinggong', label: '轻功', description: '腾挪身法', default_score: 10, source_chapters: [1] },
    { key: 'jianghu', label: '江湖', description: '人情阅历', default_score: 10, source_chapters: [1] },
  ],
  action_rules: [],
};

const mocks = vi.hoisted(() => ({ ruleTarget: vi.fn(), mutate: vi.fn(), error: null as unknown }));

vi.mock('@/entities/narrative', () => ({
  useGenerateGameRules: (novelId: string) => ({
    mutate: (...args: unknown[]) => {
      mocks.ruleTarget(novelId);
      mocks.mutate(...args);
    },
    isPending: false,
    isError: mocks.error !== null,
    error: mocks.error,
  }),
}));

const narrativeRules = {
  mode: 'narrative',
  canon_model_version: null,
  template_schema_version: null,
  template_prompt_version: null,
  attributes: {},
};

const advancedRules = {
  mode: 'advanced',
  canon_model_version: 3,
  template_schema_version: 1,
  template_prompt_version: 'game-rules-v1',
};

function renderEntry({
  novelId = 'novel',
  checkpointChapter = 1,
  locations = [{ id: 'temple', name: '破庙' }],
  background = '独自行走江湖',
  capabilities = ['听风'],
} = {}) {
  const onSubmit = vi.fn().mockResolvedValue(undefined);
  const props = {
    novelId,
    checkpointChapter,
    unlockedThroughChapter: checkpointChapter,
    locations,
    isPending: false,
    isTimelineLocked: false,
    onCheckpointChange: vi.fn(),
    onSubmit,
  };
  const { rerender } = render(<PlayerEntryForm {...props} />);
  fireEvent.change(screen.getByLabelText('名字'), { target: { value: '燕七' } });
  fireEvent.change(screen.getByLabelText('背景'), { target: { value: background } });
  fireEvent.change(screen.getByLabelText('能力（用逗号分隔）'), { target: { value: capabilities.join('，') } });
  const button = screen.getByRole<HTMLButtonElement>('button', { name: '进入故事' });
  return {
    onSubmit,
    rerender,
    props,
    button,
    form: button.form!,
    advanced: screen.getByRole('checkbox', { name: /启用小说专属 D20/ }),
    input: {
      checkpoint_chapter: checkpointChapter,
      name: '燕七',
      background,
      capabilities,
      location_id: locations[0]?.id ?? null,
      inventory: [],
    },
  };
}

const seriesFixtures = [
  {
    seriesId: 'series-1', sourceNovel: 'source-novel', targetNovel: 'novel', canonVersion: 3,
    seriesName: '山海系列', sharedBackground: '共享的基础世界背景', playerBackground: '角色自己的经历',
  },
  {
    seriesId: 'series-2', sourceNovel: 'another-source-novel', targetNovel: 'another-target-novel', canonVersion: 6,
    seriesName: '江河系列', sharedBackground: '江河系列的共享背景', playerBackground: '角色沿江追寻故乡',
  },
] as const;

type SeriesFixture = (typeof seriesFixtures)[number];

function prepareSeriesEntry(fixture: SeriesFixture, revision: number, qinggong: number) {
  const { seriesId, sourceNovel, targetNovel, canonVersion, seriesName, sharedBackground, playerBackground } = fixture;
  const sourceTemplate: GameRuleTemplate = {
    ...structuredClone(template),
    novel_id: sourceNovel,
    canon_model_version: canonVersion,
    series: {
      binding: { series_id: seriesId, revision },
      target_novel_id: targetNovel,
      name: seriesName,
      background: sharedBackground,
    },
  };
  const originalTemplate = structuredClone(sourceTemplate);
  mocks.mutate.mockImplementation((_input, options) => options.onSuccess(sourceTemplate));
  const entry = renderEntry({ novelId: targetNovel, background: playerBackground });
  fireEvent.click(entry.advanced);
  fireEvent.click(screen.getByRole('button', { name: '生成小说专属规则' }));
  expect(mocks.ruleTarget.mock.calls).toEqual([[targetNovel]]);
  expect(screen.getByText(`系列共享基础规则：${seriesName}`)).toBeTruthy();
  expect(screen.getByText(sharedBackground)).toBeTruthy();
  expect(screen.getByText(/规则出处来自系列来源书。角色属性点、装备和阅读进度仍各自独立。/)).toBeTruthy();
  const attributes = { qinggong, jianghu: 20 - qinggong };
  if (qinggong !== 10) {
    const [lightness, experience] = screen.getAllByRole('spinbutton');
    fireEvent.change(lightness, { target: { value: String(attributes.qinggong) } });
    fireEvent.change(experience, { target: { value: String(attributes.jianghu) } });
  }
  expect(screen.getByText('属性点 20 / 20')).toBeTruthy();
  return { ...entry, attributes, sourceTemplate, originalTemplate };
}

function assertSeriesSubmission(fixture: SeriesFixture, revision: number, qinggong: number) {
  const { form, onSubmit, input, attributes, sourceTemplate, originalTemplate } = prepareSeriesEntry(fixture, revision, qinggong);
  expect(form.checkValidity()).toBe(true);
  act(() => form.requestSubmit());
  expect(onSubmit.mock.calls).toEqual([[{
    ...input,
    rules: {
      ...advancedRules,
      canon_model_version: fixture.canonVersion,
      attributes,
      series_binding: { series_id: fixture.seriesId, revision },
    },
  }]]);
  expect(sourceTemplate).toStrictEqual(originalTemplate);
}

describe('PlayerEntryForm advanced rules', () => {
  beforeEach(() => {
    setLocale('zh-CN');
    mocks.error = null;
    template.novel_id = 'novel';
    template.series = undefined;
    mocks.ruleTarget.mockClear();
    mocks.mutate.mockReset();
    mocks.mutate.mockImplementation((_input, options) => options.onSuccess(template));
  });

  it.each([
    { scenario: 'without locations', locations: [] },
    { scenario: 'with a selectable location', locations: [{ id: 'temple', name: '破庙' }] },
  ])('accepts an unspecified location $scenario', ({ locations }) => {
    const { form, input, onSubmit, button } = renderEntry({ locations });
    const startingLocation = screen.getByRole<HTMLSelectElement>('combobox', { name: /初始地点/ });
    if (locations.length) fireEvent.change(startingLocation, { target: { value: '' } });
    expect(startingLocation.value).toBe('');
    expect(button.disabled).toBe(false);
    act(() => form.requestSubmit());
    expect(onSubmit.mock.calls).toEqual([[{ ...input, location_id: null, rules: narrativeRules }]]);
  });

  it.each([
    ['game_rules_unavailable_at_progress', 422, '小说专属规则引用了尚未解锁的章节。请继续阅读后重试，也可关闭高级项，以纯叙事模式进入故事。'],
    ['game_rule_sources_unavailable', 422, '当前小说的世界规则不足以生成基础检定。可关闭高级项，以纯叙事模式进入故事。'],
    ['series_rule_source_unavailable', 409, '系列来源书的 D20 规则尚未生成。可先以纯叙事模式进入故事，或在书架的系列管理中生成来源书规则。'],
    ['series_background_pending', 409, '请先在书架的系列管理中确认共享世界背景，再启用系列 D20 规则。也可关闭高级项，以纯叙事模式进入故事。'],
    ['canon_unavailable', 409, '小说解析尚未完成，请等待解析成功后生成规则。'],
  ])('blocks rejected template %s until the reader switches modes', (code, status, message) => {
    mocks.mutate.mockImplementation(() => {
      mocks.error = new AxiosError('Request failed', undefined, undefined, undefined, {
        status,
        data: { error: { code, message: 'upstream message' } },
      } as never);
    });
    const { advanced, form, input, onSubmit, props, rerender, button } = renderEntry();
    fireEvent.click(advanced);
    expect(mocks.mutate).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: '生成小说专属规则' }));
    rerender(<PlayerEntryForm {...props} />);
    expect(screen.getByRole('alert').textContent).toBe(message);
    expect(screen.queryByText('upstream message')).toBeNull();
    expect(form.checkValidity()).toBe(true);
    act(() => form.requestSubmit());
    expect(onSubmit).not.toHaveBeenCalled();
    expect(button.disabled).toBe(true);

    fireEvent.click(advanced);
    expect(screen.queryByRole('alert')).toBeNull();
    expect(button.disabled).toBe(false);
    act(() => form.requestSubmit());
    expect(onSubmit.mock.calls).toEqual([[{ ...input, rules: narrativeRules }]]);
    expect(mocks.mutate).toHaveBeenCalledOnce();
  });

  it.each([
    ['a missing template', null, true, false],
    ['an unspent budget', [9, 10], true, false],
    ['an overspent budget', [11, 10], true, false],
    ['the default allocation', [10, 10], true, true],
    ['an integer at each limit', [12, 8], true, true],
    ['out-of-range integers with the exact total', [13, 7], false, false],
    ['fractions with the exact total', [10.5, 9.5], false, false],
  ] as const)('checks native submission with %s', (scenario, scores, nativeValid, accepted) => {
    const { advanced, form, input, onSubmit, button } = renderEntry({
      checkpointChapter: 2,
      background: '破庙里的落魄刀客',
      capabilities: ['听风', '辨穴'],
    });
    fireEvent.click(advanced);
    if (scores) {
      fireEvent.click(screen.getByRole('button', { name: '生成小说专属规则' }));
      expect(mocks.mutate).toHaveBeenCalledOnce();
      expect(screen.getByText('属性点 20 / 20')).toBeTruthy();
      screen.getAllByRole('spinbutton').forEach((input, index) => {
        fireEvent.change(input, { target: { value: String(scores[index]) } });
      });
    }
    expect(form.checkValidity()).toBe(nativeValid);
    // Exercise the same submit guard when native validation blocks the score.
    form.noValidate = !nativeValid;
    act(() => form.requestSubmit());
    expect(onSubmit.mock.calls).toEqual(accepted && scores ? [[{
      ...input,
      rules: { ...advancedRules, attributes: { qinggong: scores[0], jianghu: scores[1] } },
    }]] : []);
    expect(button.disabled).toBe(!accepted);
    if (scores && !accepted) expect(screen.getByRole('alert').textContent).toContain('8–12 的整数');

    if (scenario === 'out-of-range integers with the exact total') {
      form.noValidate = false;
      const [qinggong, jianghu] = screen.getAllByRole('spinbutton');
      fireEvent.change(qinggong, { target: { value: '12' } });
      fireEvent.change(jianghu, { target: { value: '8' } });
      expect(form.checkValidity()).toBe(true);
      expect(button.disabled).toBe(false);
      expect(screen.queryByRole('alert')).toBeNull();
      fireEvent.click(button);
      expect(onSubmit.mock.calls).toEqual([[{
        ...input,
        rules: { ...advancedRules, attributes: { qinggong: 12, jianghu: 8 } },
      }]]);
    }
  });

  it.each(['isPending', 'isTimelineLocked'] as const)('blocks native submission when %s', lock => {
    const { advanced, form, onSubmit, props, rerender, button } = renderEntry();
    fireEvent.click(advanced);
    fireEvent.click(screen.getByRole('button', { name: '生成小说专属规则' }));
    expect(button.disabled).toBe(false);
    rerender(<PlayerEntryForm {...props} {...{ [lock]: true }} />);
    expect(form.checkValidity()).toBe(true);
    act(() => form.requestSubmit());
    expect(onSubmit).not.toHaveBeenCalled();
    expect(button.disabled).toBe(true);
  });

  it('submits the exact series binding while keeping the template source novel', () => {
    assertSeriesSubmission(seriesFixtures[0], 1, 10);
  });

  const otherSeriesAllocations = seriesFixtures.flatMap(fixture =>
    [1, 7].flatMap(revision =>
      [8, 9, 10, 11, 12]
        .filter(qinggong => fixture !== seriesFixtures[0] || revision !== 1 || qinggong !== 10)
        .map(qinggong => ({ fixture, seriesId: fixture.seriesId, revision, qinggong })),
    ),
  );
  it.each(otherSeriesAllocations)('submits shared rule allocation $qinggong for $seriesId revision $revision',
    ({ fixture, revision, qinggong }) => assertSeriesSubmission(fixture, revision, qinggong),
  );

  it('submits narrative rules after switching back from an edited shared allocation', () => {
    const { advanced, form, input, onSubmit, sourceTemplate, originalTemplate } = prepareSeriesEntry(seriesFixtures[1], 7, 12);
    fireEvent.click(advanced);
    expect(screen.queryAllByRole('spinbutton')).toHaveLength(0);
    expect(form.checkValidity()).toBe(true);
    act(() => form.requestSubmit());
    expect(onSubmit.mock.calls).toEqual([[{ ...input, rules: narrativeRules }]]);
    expect(sourceTemplate).toStrictEqual(originalTemplate);
  });
});
