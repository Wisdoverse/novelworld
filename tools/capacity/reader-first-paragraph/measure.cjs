const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const { createRequire } = require('node:module');
const path = require('node:path');
const crypto = require('node:crypto');
const { execFileSync } = require('node:child_process');
const { gzipSync } = require('node:zlib');
const { setTimeout: delay } = require('node:timers/promises');

const frontend = path.resolve(process.env.NW_FRONTEND ?? process.cwd());
const output = path.resolve(process.env.NW_OUTPUT ?? '.');
const executablePath = process.env.NW_CHROMIUM;
const mode = process.argv[2] ?? 'registered';
const settled = mode === 'settled' || mode === 'settled-smoke';
const quietMs = 1000;
const settleTimeoutMs = 10000;
const sanitized = message => message.split('\nBrowser logs:')[0]
  .replace(/http:\/\/127\.0\.0\.1:\d+/g, '<loopback>')
  .replace(/\/(?:tmp|var\/tmp|home|workspace)\/[^\s]+/g, '<local-file>');
assert(['smoke', 'registered', 'controls', 'settled', 'settled-smoke'].includes(mode));
assert(executablePath, 'pin NW_CHROMIUM to the registered browser executable');
const dependencies = createRequire(path.join(frontend, 'package.json'));
const ts = dependencies('typescript');
const { chromium } = dependencies('@playwright/test');
const digest = value => crypto.createHash('sha256').update(value).digest('hex');
const fingerprint = (dir, name) => digest(fs.readFileSync(path.join(dir, name)));
const candidate = process.env.NW_CANDIDATE_FRONTEND;
const comparing = Boolean(candidate);
const fixtureSources = new Map();
for (const name of ['fixtures', 'stubs']) {
  const filename = path.join(frontend, 'e2e', name + '.ts');
  const src = fs.readFileSync(filename, 'utf8');
  fixtureSources.set(name, { sha256: digest(src), cjs: ts.transpileModule(src, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 }
  }).outputText });
}
const modules = {};
function fixture(name) {
  if (modules[name]) return modules[name].exports;
  const module = { exports: {} };
  modules[name] = module;
  new Function('require', 'module', 'exports', fixtureSources.get(name).cjs)(
    specifier => specifier === './fixtures' ? fixture('fixtures') : dependencies(specifier),
    module, module.exports
  );
  return module.exports;
}
const { CHAPTER, NOVEL, PROGRESS, SETUP_STATUS, USER } = fixture('fixtures');
const { installStubs } = fixture('stubs');

function loadBuild(dir) {
  const dist = path.join(dir, 'dist');
  const manifest = JSON.parse(fs.readFileSync(path.join(dist, '.vite/manifest.json'), 'utf8'));
  const entry = Object.keys(manifest).find(key => manifest[key].isEntry);
  const reader = Object.keys(manifest).find(key => key.includes('pages/reader') && manifest[key].isDynamicEntry);
  const login = Object.keys(manifest).find(key => key.includes('pages/login') && manifest[key].isDynamicEntry);
  const home = Object.keys(manifest).find(key => key.includes('pages/home') && manifest[key].isDynamicEntry);
  assert(entry && reader && login && home, Object.keys(manifest));
  function assets(key, result = new Set()) {
    const chunk = manifest[key];
    if (result.has('/' + chunk.file)) return result;
    result.add('/' + chunk.file);
    for (const css of chunk.css ?? []) result.add('/' + css);
    for (const imported of chunk.imports ?? []) assets(imported, result);
    return result;
  }
  const shared = assets(entry);
  const readerAssets = [...assets(reader)].filter(asset => !shared.has(asset));
  const loginAssets = assets(login);
  const privateReaderAssets = readerAssets.filter(asset => !loginAssets.has(asset));
  const homeAssets = assets(home);
  const unrelatedReaderAssets = readerAssets.filter(asset => !homeAssets.has(asset));
  for (const group of [privateReaderAssets, unrelatedReaderAssets]) {
    assert(group.includes('/' + manifest[reader].file), 'reader entry must be private');
  }
  const files = new Map();
  for (const dirent of fs.readdirSync(dist, { recursive: true, withFileTypes: true })) {
    if (!dirent.isFile()) continue;
    const abs = path.join(dirent.parentPath, dirent.name);
    const rel = '/' + path.relative(dist, abs);
    const extension = path.extname(abs);
    const type = { '.js': 'application/javascript', '.css': 'text/css', '.html': 'text/html',
                   '.svg': 'image/svg+xml', '.png': 'image/png' }[extension] ?? 'application/octet-stream';
    const raw = fs.readFileSync(abs);
    const zipped = ['.js', '.css', '.html'].includes(extension);
    files.set(rel, { type, raw, encoded: zipped ? gzipSync(raw, { level: 6 }) : raw, zipped });
  }
  return { entry, reader, readerAssets, privateReaderAssets, unrelatedReaderAssets, files,
    git: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: dir, encoding: 'utf8' }).trim(),
    lock_sha256: fingerprint(dir, 'pnpm-lock.yaml'),
    fixtures: Object.fromEntries([...fixtureSources].map(([key]) => [key, fingerprint(dir, 'e2e/' + key + '.ts')])),
    assetProof: Object.fromEntries([...files].filter(([key]) => key.startsWith('/assets/') || key === '/index.html')
      .map(([key, file]) => [key, { sha256: digest(file.raw), bytes: file.raw.length, encoded: file.encoded.length }])),
  };
}
const builds = { baseline: loadBuild(frontend) };
if (comparing) {
  builds.candidate = loadBuild(path.resolve(candidate));
  assert.equal(builds.baseline.lock_sha256, builds.candidate.lock_sha256);
  assert.deepEqual(builds.baseline.fixtures, builds.candidate.fixtures);
}

const plans = {
  explicit: { pathname: '/reader/novel-1/3', chapter: 3 },
  neutral: { pathname: '/reader/novel-1', chapter: 2 },
};
const firstParagraph = (book, chapter) => `测量用正文：${book} 第${chapter}章。北塔的灯光照过海面，读者看见了这段文字。`;
const text = (book, chapter) => firstParagraph(book, chapter) + '\n\n旅人缓缓走下石阶，船在夜里等候。';
const generatedParagraph = chapter => `测量用生成正文：novel-1 第${chapter}章。旅人沿着不同的航线抵达了南港。`;
const states = new Map();
const send = (res, status, value) => {
  const raw = JSON.stringify(value);
  res.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store',
                         'Content-Length': Buffer.byteLength(raw) });
  res.end(raw);
};
const server = http.createServer(async (req, res) => {
  let state;
  try {
    const pathname = new URL(req.url, 'http://fixture.invalid').pathname;
    state = states.get(req.headers['x-nw-fixture-navigation']);
    if (!state) return send(res, 410, { code: 'expired_fixture_navigation' });
    if (!pathname.startsWith('/api/')) {
      const { files } = builds[state.variant];
      const file = files.get(pathname) ?? (pathname === '/' || pathname === '/login' || pathname.startsWith('/reader/') ? files.get('/index.html') : null);
      if (!file) return send(res, 404, {});
      res.writeHead(200, {
        'Content-Type': file.type, 'Content-Length': file.encoded.length,
        'Cache-Control': 'no-store', ...(file.zipped ? { 'Content-Encoding': 'gzip' } : {}),
      });
      return res.end(file.encoded);
    }
    const route = pathname.slice(4);
    if (route === '/setup/status') return send(res, 200, SETUP_STATUS);
    if (route === '/auth/me') {
      if (req.headers.authorization !== 'Bearer e2e-access-token') return send(res, 401, {});
      state.authenticated = true;
      return send(res, 200, USER);
    }
    if (route === '/auth/refresh') return send(res, 401, {});
    if (!state.authenticated || req.headers.authorization !== 'Bearer e2e-access-token') {
      state.unauthorizedData.push({ route, method: req.method });
      return send(res, 401, {});
    }
    const match = route.match(/^\/(progress|novels|narrative)\/(novel-[12])(?:\/chapters\/(\d+))?$/);
    if (!match) return await state.stub({
      request: () => ({ method: () => req.method, headers: () => req.headers, url: () => 'http://fixture.invalid' + req.url }),
      fulfill: async response => {
        res.writeHead(response.status, { 'Content-Type': response.contentType, 'Cache-Control': 'no-store' });
        res.end(response.body ?? '');
      },
    });
    const [, resource, book, chapter] = match;
    assert.equal(book, 'novel-1', 'unexpected requested book');
    if (resource === 'progress') {
      if (req.method === 'PUT') {
        let body = '';
        for await (const chunk of req) body += chunk;
        const update = JSON.parse(body);
        if ('current_chapter' in update) {
          state.progress = update.current_chapter;
          if (settled) state.lastRead = new Date(Date.parse(state.lastRead) + 1000).toISOString();
        }
      }
      return send(res, 200, { ...PROGRESS, novel_id: book, current_chapter: state.progress, last_read_at: state.lastRead });
    }
    if (!chapter) return send(res, 200, { ...NOVEL, id: book });
    const chapterNumber = Number(chapter);
    const renderedBook = state.wrongFixture ? 'novel-2' : book;
    if (resource === 'narrative') {
      return send(res, 200, { chapter_number: chapterNumber,
        content: state.generated ? generatedParagraph(chapterNumber) : text(renderedBook, chapterNumber),
        generated: state.generated });
    }
    return send(res, 200, { ...CHAPTER, id: `ch-${book}-${chapter}`, novel_id: book,
                            chapter_number: chapterNumber, content: text(renderedBook, chapterNumber),
                            is_key_node: false });
  } catch (error) {
    if (state) state.error = error;
    if (!res.headersSent) send(res, 500, {});
    else res.end();
  }
});
server.keepAliveTimeout = 120000;
server.headersTimeout = 180000;
function observer() {
  const data = { element: null, raf: null, candidates: [], supported: PerformanceObserver.supportedEntryTypes.includes('element') };
  window.__nw760 = data;
  if (data.supported) {
    new PerformanceObserver(list => {
      for (const entry of list.getEntries()) {
        if (entry.identifier !== 'nw-reader-first' || entry.renderTime <= 0
            || entry.intersectionRect.width <= 0 || entry.intersectionRect.height <= 0) continue;
        data.element ??= { t: entry.renderTime, text: entry.element?.textContent?.trim() };
      }
    }).observe({ type: 'element', buffered: true });
  }
  let marked;
  let previous;
  const inspect = () => {
    const el = document.querySelector('.reader-content p');
    const actual = el?.textContent?.trim();
    if (!actual) return;
    if (previous !== actual) {
      previous = actual;
      data.candidates.push({ t: performance.now(), text: actual });
    }
    if (marked === el) return;
    marked = el;
    el.setAttribute('elementtiming', 'nw-reader-first');
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const bounds = el.getBoundingClientRect();
      if (el.isConnected && bounds.height > 0 && bounds.width > 0 && bounds.y <= innerHeight && bounds.bottom >= 0
          && el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) {
        data.raf ??= { t: performance.now(), text: el.textContent?.trim() };
      }
    }));
  };
  new MutationObserver(inspect).observe(document, { childList: true, subtree: true, characterData: true });
}

function analyze(raw, readerAssets) {
  const { route, observed, resources, requests, chapter } = raw;
  const painted = observed.raf;
  assert(painted, `missing Chromium paragraph visibility for ${route} (${JSON.stringify(observed)})`);
  assert.equal(painted.text, firstParagraph('novel-1', chapter), 'wrong-scope first visible paragraph');
  const result = { visible: painted.t };
  const find = pathname => resources.filter(resource => resource.path === pathname);
  const successful = pathname => find(pathname).filter(resource => resource.status === 200 && resource.end > resource.start);
  const setup = successful('/api/setup/status');
  const auth = successful('/api/auth/me');
  if (setup.length !== 1 || auth.length !== 1) return { ...result, attributionError: 'missing auth gate resource timing' };
  const gateStart = setup[0].start;
  const gateEnd = Math.max(setup[0].end, auth[0].end);
  assert(auth[0].start >= setup[0].end - 1, 'auth unexpectedly preceded setup response');
  assert(requests.every(request => !request.path.startsWith('/api/') || request.start === null || request.start >= gateEnd - 2
      || ['/api/setup/status', '/api/auth/me'].includes(request.path)), 'premature API data request');
  const canonical = successful('/api/novels/novel-1/chapters/' + chapter);
  const effective = successful('/api/narrative/novel-1/chapters/' + chapter);
  if (!canonical.length) return { ...result, gateStart, gateEnd, attributionError: 'missing canonical chapter resource timing' };
  assert(canonical[0].start >= gateEnd - 1, 'chapter requested before authorization');
  assert(canonical[0].end <= painted.t + 1, 'canonical response arrived after paragraph');
  if (route === 'neutral' && !effective.length) return { ...result, gateStart, gateEnd, attributionError: 'missing effective chapter resource timing' };
  const firstReaderData = Math.min(...resources
    .filter(resource => /^\/api\/(novels|narrative|progress)\//.test(resource.path))
    .map(resource => resource.start));
  const allGateToReaderData = Math.max(0, firstReaderData - gateEnd);
  Object.assign(result, { gateStart, gateEnd, firstReaderData, chapterStart: canonical[0].start,
                          chapterEnd: canonical[0].end, generousVisible: painted.t - allGateToReaderData });

  const completedAssets = readerAssets.flatMap(asset => {
    const first = successful(asset).filter(resource => resource.encoded > 0)
      .sort((a,b) => a.end - b.end)[0];
    return first ? [first] : [];
  });
  const missingAssets = readerAssets.filter(asset => !completedAssets.some(resource => resource.path === asset));
  if (missingAssets.length) return { ...result, attributionError: 'missing completed exclusive asset', missingAssets };
  const moduleStart = Math.min(...completedAssets.map(resource => resource.start));
  const moduleEnd = Math.max(...completedAssets.map(resource => resource.end));
  if (moduleStart < gateEnd - 1 || moduleEnd > painted.t + 1) {
    return { ...result, attributionError: 'unexpected exclusive asset timing', moduleStart, moduleEnd };
  }
  const maxOverlap = Math.min(gateEnd - gateStart, moduleEnd - moduleStart);
  return { ...result, moduleStart, moduleEnd, maxOverlap, optimisticVisible: painted.t - maxOverlap };
}


function recordApi(page, origin) {
  const calls = new Map();
  let lastActivity = Date.now();
  page.on('request', request => {
    const url = new URL(request.url());
    if (url.origin !== origin || !url.pathname.startsWith('/api/')) return;
    const method = request.method();
    const query = [];
    let unexpectedQuery = false;
    for (const [key, value] of url.searchParams) {
      if ((key === 'checkpoint_chapter' && /^\d+$/.test(value)) || (key === 'chapter_chat' && value === 'true')) {
        query.push([key, value]);
      } else {
        unexpectedQuery = true;
      }
    }
    const call = { method, path: url.pathname, query: query.sort(), startedAt: Date.now() };
    if (unexpectedQuery) call.unexpectedQuery = true;
    if (request.postData() !== null) {
      const expected = method === 'PUT' && url.pathname === '/api/progress/novel-1';
      try {
        const body = expected ? request.postDataJSON() : null;
        if (body && Object.keys(body).length === 1 && Number.isInteger(body.current_chapter)) {
          call.body = { current_chapter: body.current_chapter };
        } else {
          call.unexpectedBody = true;
        }
      } catch {
        call.unexpectedBody = true;
      }
    }
    calls.set(request, call);
    lastActivity = call.startedAt;
  });
  page.on('response', response => {
    const call = calls.get(response.request());
    if (!call) return;
    call.status = response.status();
    call.respondedAt = lastActivity = Date.now();
  });
  page.on('requestfinished', async request => {
    const call = calls.get(request);
    if (!call) return;
    if (call.method === 'GET' && call.status === 200 && call.path === '/api/progress/novel-1') {
      try {
        const response = await request.response();
        const value = await response.json();
        call.progress = {
          current_chapter: Number.isInteger(value.current_chapter) ? value.current_chapter : null,
          last_read_at: /^2025-01-01T00:00:\d\d(?:\.000)?Z$/.test(value.last_read_at) ? value.last_read_at : null,
          user_id: value.user_id === USER.id ? USER.id : null,
          novel_id: value.novel_id === 'novel-1' ? 'novel-1' : null,
        };
      } catch {
        call.outcome = 'invalid_progress_response';
      }
    }
    call.outcome ??= 'finished';
    call.endedAt = lastActivity = Date.now();
  });
  page.on('requestfailed', request => {
    const call = calls.get(request);
    if (!call) return;
    call.outcome = 'failed';
    call.endedAt = lastActivity = Date.now();
  });
  return { calls, lastActivity: () => lastActivity };
}

async function settleReader(page, traffic, state, plan) {
  const first = await page.evaluate(() => ({
    ...window.__nw760.raf, at: performance.timeOrigin + window.__nw760.raf.t,
  }));
  const canonical = firstParagraph('novel-1', plan.chapter);
  const generated = generatedParagraph(plan.chapter);
  const label = text => text === canonical ? 'canonical' : text === generated ? 'generated' : 'unexpected';
  const firstLabel = label(first.text);
  const deadline = first.at + settleTimeoutMs;
  const progressPath = '/api/progress/novel-1';
  const expectedLastRead = plan.chapter === 3 ? '2025-01-01T00:00:01.000Z' : PROGRESS.last_read_at;
  const expectedProgress = { current_chapter: plan.chapter, last_read_at: expectedLastRead,
    user_id: USER.id, novel_id: 'novel-1' };
  const successful = call => call.outcome === 'finished' && call.status >= 200 && call.status < 300;
  const path = (resource, chapter) => `/api/${resource}/novel-1/chapters/${chapter}`;
  function snapshot() {
    return {
      firstLabel, firstVisibleMs: first.t,
      api: [...traffic.calls.values()].map(({ startedAt, respondedAt, endedAt, ...record }) => ({
        ...record, startFromParagraphMs: startedAt - first.at,
        ...(respondedAt === undefined ? {} : { responseFromParagraphMs: respondedAt - first.at }),
        ...(endedAt === undefined ? {} : { endFromParagraphMs: endedAt - first.at }),
      })),
      persisted: { current_chapter: state.progress, last_read_at: state.lastRead, user_id: USER.id, novel_id: 'novel-1' },
    };
  }
  try {
    assert(firstLabel === 'canonical' || (state.generated && firstLabel === 'generated'), 'first paragraph has wrong scope');
    while (Date.now() <= deadline) {
      const calls = [...traffic.calls.values()];
      const changes = calls.filter(call => call.method !== 'GET');
      const write = changes[0];
      const reads = calls.filter(call => call.path === progressPath && call.method === 'GET' && successful(call));
      const readback = reads.at(-1);
      const routeComplete = plan.chapter === 3
        ? changes.length === 1 && write.method === 'PUT' && write.path === progressPath
          && write.body?.current_chapter === 3 && successful(write) && readback?.startedAt >= write.respondedAt
        : changes.length === 0;
      const chaptersComplete = ['novels', 'narrative'].every(resource => calls.some(call =>
        call.path === path(resource, plan.chapter) && call.method === 'GET' && successful(call)));
      const quiet = Date.now() - Math.max(first.at, traffic.lastActivity());
      if (routeComplete && chaptersComplete && readback && quiet >= quietMs
        && calls.every(call => call.outcome)) {
        assert.deepEqual(readback.progress, expectedProgress);
        assert.equal(new URL(page.url()).pathname, `/reader/novel-1/${plan.chapter}`);
        const visible = await Promise.race([
          page.evaluate(() => {
            const paragraph = document.querySelector('.reader-content p');
            if (!paragraph) return null;
            const bounds = paragraph.getBoundingClientRect();
            return bounds.height > 0 && bounds.width > 0 && bounds.y <= innerHeight && bounds.bottom >= 0
              && paragraph.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })
              ? { text: paragraph.textContent.trim(), checked: performance.now(), transitions: window.__nw760.candidates }
              : null;
          }),
          delay(Math.max(0, deadline - Date.now()), null, { ref: false }),
        ]);
        if (!visible || visible.text !== (state.generated ? generated : canonical)) {
          await delay(25);
          continue;
        }
        if (traffic.lastActivity() > Date.now() - quietMs || Date.now() > deadline) continue;
        assert(calls.every(call => !call.unexpectedQuery && !call.unexpectedBody), 'unrecognized synthetic API payload');
        assert(calls.every(call => !/^\/api\/(novels|narrative|progress)\//.test(call.path)
          || call.path.split('/')[3] === 'novel-1'), 'reader API request escaped the fixture book');
        const auth = calls.find(call => call.path === '/api/auth/me' && successful(call));
        assert(auth && calls.every(call => ['/api/setup/status', '/api/auth/me'].includes(call.path)
          || call.startedAt >= auth.respondedAt), 'reader API request preceded the authorized response');
        const result = snapshot();
        assert.deepEqual(result.persisted, expectedProgress);
        return { ...result, finalLabel: label(visible.text), finalVisibleCheckMs: visible.checked, quietMs: quiet,
          paragraphTransitions: visible.transitions.map(({ t, text }) => ({ t, label: label(text) })),
          settledAfterParagraphMs: Date.now() - first.at, readback: readback.progress };
      }
      await delay(25);
    }
    throw new Error('owned reader API or paragraph did not settle by the registered cutoff');
  } catch (error) {
    error.raw = snapshot();
    throw error;
  }
}

async function main() {
  fs.mkdirSync(output, { recursive: true });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const origin = 'http://127.0.0.1:' + server.address().port;
  const browser = await chromium.launch({ executablePath, headless: true, args: ['--disable-background-networking'] });
  const metadata = { chromium: browser.version(), playwright: dependencies('@playwright/test/package.json').version,
    vite: dependencies('vite/package.json').version, node: process.version, mode, plans,
    viewport: '1280x800 DPR1', network: 'unthrottled loopback', stage: 'synthetic HTTP fixture, server-side existing stub table',
    compression: 'gzip level 6 (HTML, JS, CSS)', endpoint: 'first viewport-visible paragraph after two animation frames',
    ...(settled ? { settledCutoff: { quietMs, settleTimeoutMs } } : {}),
    builds: Object.fromEntries(Object.entries(builds).map(([variant, { files, ...build }]) => [variant, build])),
  };
  fs.writeFileSync(path.join(output, mode + '-metadata.json'), JSON.stringify(metadata, null, 2) + '\n');
  let serial = 0;
  async function visit({ route, block, warmup, variant, generated = false }, control) {
    const { readerAssets, privateReaderAssets, unrelatedReaderAssets } = builds[variant];
    const plan = control === 'unrelated' ? { pathname: '/' } : plans[route];
    const id = 'nav-' + ++serial;
    const state = { variant, progress: 2, lastRead: PROGRESS.last_read_at, generated,
      authenticated: false, unauthorizedData: [], wrongFixture: control === 'wrong' };
    states.set(id, state);
    let context;
    let traffic;
    let attempted = false;
    try {
      const invalidAccess = 'e2e-invalid-token';
      const storedSession = [{ name: 'auth_token', value: invalidAccess }];
      if (control === 'denied') storedSession.push({ name: 'refresh_token', value: 'e2e-invalid-refresh-token' });
      const storageState = control === 'denied' || control === 'retained'
        ? { cookies: [], origins: [{ origin, localStorage: storedSession }] } : undefined;
      context = await browser.newContext({ storageState, viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1,
        serviceWorkers: 'block', locale: 'zh-CN', reducedMotion: 'no-preference', extraHTTPHeaders: { 'x-nw-fixture-navigation': id } });
      await context.addInitScript(observer);
      const page = await context.newPage();
      if (settled) traffic = recordApi(page, origin);
      await installStubs({
        route: async (pattern, handler) => { if (pattern === '**/api/**') state.stub = handler; },
        addInitScript: async () => {},
      }, { authenticated: false });
      assert(state.stub);
      if (!control || control === 'wrong' || control === 'unrelated') await page.addInitScript(() => {
        localStorage.setItem('auth_token', 'e2e-access-token');
        localStorage.setItem('refresh_token', 'e2e-refresh-token');
      });
      const cdp = await context.newCDPSession(page);
      await cdp.send('Network.enable');
      await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
      await cdp.send('Network.setBlockedURLs', { urls: ['https://fonts.googleapis.com/*', 'https://fonts.gstatic.com/*'] });
      const networkFailures = [];
      const networkLog = new Map();
      cdp.on('Network.requestWillBeSent', event => {
        if (event.request.url.startsWith(origin + '/')) networkLog.set(event.requestId, {
          path: new URL(event.request.url).pathname, method: event.request.method, start: event.timestamp, encodedBodyBytes: 0,
        });
      });
      cdp.on('Network.responseReceived', event => {
        const record = networkLog.get(event.requestId);
        if (record) Object.assign(record, { status: event.response.status });
      });
      cdp.on('Network.dataReceived', event => {
        const record = networkLog.get(event.requestId);
        if (record) record.encodedBodyBytes += event.encodedDataLength;
      });
      cdp.on('Network.loadingFinished', event => {
        const record = networkLog.get(event.requestId);
        if (record) Object.assign(record, { end: event.timestamp, wireBytes: event.encodedDataLength, completed: true });
      });
      cdp.on('Network.loadingFailed', event => {
        if (!event.blockedReason) networkFailures.push(event.errorText);
        const record = networkLog.get(event.requestId);
        if (record) Object.assign(record, { end: event.timestamp, canceled: !!event.canceled, error: event.errorText });
      });
      const recorded = [];
      const errors = [];
      page.on('request', request => recorded.push(request));
      page.on('pageerror', error => errors.push(error.message));
      let authResponse;
      const authStatuses = [];
      page.on('response', response => {
        const pathname = new URL(response.url()).pathname;
        if (pathname === '/api/auth/me') authResponse = response;
        if (pathname === '/api/auth/me' || pathname === '/api/auth/refresh') {
          authStatuses.push({ path: pathname, status: response.status() });
        }
      });
      attempted = true;
      await page.goto(origin + plan.pathname, { waitUntil: 'domcontentloaded', timeout: settled ? 30000 : 180000 });
      if (control === 'unrelated') {
        await page.locator('main h1').first().waitFor({ timeout: 30000 });
        assert.equal(new URL(page.url()).pathname, '/');
        assert.equal(authResponse?.status(), 200);
        assert(!recorded.some(request => unrelatedReaderAssets.includes(new URL(request.url()).pathname)));
        assert(!recorded.some(request => /^\/api\/(novels|progress|narrative)\//.test(new URL(request.url()).pathname)));
        assert.equal(await page.locator('.reader-content p').count(), 0);
        assert.equal(await page.evaluate(() => performance.getEntriesByName('nw760:import-start').length), 0);
        return { variant, control, passed: true };
      }
      if (['anonymous', 'denied', 'retained'].includes(control)) {
        const trace = () => ({
          pathname: new URL(page.url()).pathname,
          auth: authStatuses.slice(0, 8),
          requests: [...networkLog.values()].filter(request => request.path.startsWith('/api/')
            || request.path === '/login' || readerAssets.includes(request.path))
            .slice(0, 24).map(({ path, status, canceled }) => ({ path, status, canceled })),
        });
        try {
          if (control === 'retained') {
            const alert = page.getByRole('alert');
            await alert.getByRole('button', { name: 'Retry', exact: true }).waitFor({ timeout: 30000 });
            await alert.getByRole('button', { name: 'Sign out', exact: true }).waitFor({ timeout: 30000 });
            assert.equal(new URL(page.url()).pathname, plan.pathname);
          } else {
            await page.waitForURL(/\/login$/, { timeout: 30000 });
            await page.locator('form input[autocomplete="current-password"]').waitFor({ timeout: 30000 });
          }
          assert(!recorded.some(request => /^\/api\/(novels|progress|narrative)\//.test(new URL(request.url()).pathname)));
          assert(!recorded.some(request => privateReaderAssets.includes(new URL(request.url()).pathname)));
          assert.equal(await page.locator('.reader-content p').count(), 0);
          assert.deepEqual(state.unauthorizedData, []);
          assert(await page.evaluate(expectedAccess => localStorage.getItem('auth_token') === expectedAccess
            && localStorage.getItem('refresh_token') === null, control === 'retained' ? invalidAccess : null));
          const expectedAuth = control === 'anonymous' ? [] : [{ path: '/api/auth/me', status: 401 }];
          if (control === 'denied') expectedAuth.push({ path: '/api/auth/refresh', status: 401 });
          assert.deepEqual(authStatuses, expectedAuth);
          assert.equal(await page.evaluate(() => performance.getEntriesByName('nw760:import-start').length), 0);
          return { variant, control, passed: true, ...trace() };
        } catch (error) {
          throw new Error('auth control failed: ' + JSON.stringify({ control, ...trace(),
            error: sanitized(error.message).slice(0, 300) }), { cause: error });
        }
      }
      try {
        await page.waitForFunction(() => window.__nw760.raf, undefined, { timeout: settled ? 30000 : 180000 });
      } catch (error) {
        const state = await page.evaluate(() => ({
           timing: window.__nw760, body: document.body.innerText.slice(0, 900),
           assets: performance.getEntriesByType('resource').map(e => new URL(e.name).pathname),
        }));
        const failure = new Error('paragraph visibility timed out: '+JSON.stringify(state)+' pageerror='+JSON.stringify(errors)+' network='+JSON.stringify(networkFailures),{cause:error});
        failure.raw = { network: [...networkLog.values()] };
        throw failure;
      }
      assert.equal(authResponse?.status(), 200);
      assert.equal((await authResponse.json()).id, USER.id);
      assert(state.authenticated);
      assert.deepEqual(state.unauthorizedData, []);
      assert.deepEqual(errors, []);
      assert(!state.error, state.error);
      if (settled) {
        const result = await settleReader(page, traffic, state, plan);
        try {
          assert.deepEqual(state.unauthorizedData, []);
          assert.deepEqual(errors, []);
          assert(!state.error, state.error);
        } catch (error) {
          error.raw = result;
          throw error;
        }
        return { route, block, warmup, variant, attempted, generated, chapter: plan.chapter, ...result };
      }
      const evidence = await page.evaluate(() => ({
        observed: window.__nw760, timeOrigin: performance.timeOrigin,
        resources: performance.getEntriesByType('resource').filter(entry => new URL(entry.name).origin === location.origin)
          .map(entry => ({ path: new URL(entry.name).pathname, start: entry.startTime, end: entry.responseEnd,
                           encoded: entry.encodedBodySize, transferred: entry.transferSize, status: entry.responseStatus })),
        pathname: location.pathname,
        marks: performance.getEntriesByType('mark').filter(entry => entry.name.startsWith('nw760:'))
          .map(({ name, startTime }) => ({ name, startTime })),
      }));
      const requests = recorded.filter(request => request.url().startsWith(origin)).map(request => ({
        path: new URL(request.url()).pathname, method: request.method(),
        start: request.timing().startTime > 0 ? request.timing().startTime - evidence.timeOrigin : null,
      }));
      const raw = { ...evidence, route, block, warmup, variant, attempted, chapter: plan.chapter, requests,
        network: [...networkLog.values()], user: USER.id, book: 'novel-1' };
      if (control === 'wrong') {
        assert.throws(() => analyze(raw, readerAssets), /wrong-scope first visible paragraph/);
        return { variant, control, passed: true };
      }
      try {
        return { ...raw, ...analyze(raw, readerAssets) };
      } catch (error) {
        error.raw = raw;
        throw error;
      }
    } catch (error) {
      error.attempted = attempted;
      if (settled && traffic && !error.raw?.api) {
        error.raw = { ...error.raw, api: [...traffic.calls.values()]
          .map(({ startedAt, respondedAt, endedAt, ...record }) => record) };
      }
      throw error;
    } finally {
      if (context) await context.close().catch(error => {
        if (browser.isConnected()) throw error;
      });
      states.delete(id);
    }
  }
  try {
    if (mode === 'controls') {
      let failed = false;
      for (const variant of Object.keys(builds)) {
        for (const control of ['anonymous', 'denied', 'retained', 'wrong', 'unrelated']) {
          try {
            console.log(JSON.stringify(await visit({ variant, route: 'explicit', block: 0, warmup: true }, control)));
          } catch (error) {
            failed = true;
            console.log(JSON.stringify({ variant, control, passed: false, error: sanitized(error.message) }));
          }
        }
      }
      assert(!failed, 'a browser control failed');
      return;
    }
    const file = path.join(output, mode + '.jsonl');
    const warmups = mode === 'smoke' ? 1 : 2;
    const schedule = [];
    const variants = Object.keys(builds);
    if (settled) {
      assert(comparing, 'settled follow-up requires both builds');
      const repetitions = mode === 'settled' ? 10 : 1;
      for (let block = 1; block <= repetitions; block++) {
        const arms = block % 2 ? variants : [...variants].reverse();
        const routes = block % 2 ? ['explicit', 'neutral'] : ['neutral', 'explicit'];
        for (const variant of arms) {
          for (const route of routes) schedule.push({ variant, route, block, warmup: false, generated: false });
        }
      }
      for (const variant of variants) schedule.push({ variant, route: 'neutral', block: 0, warmup: false, generated: true });
    } else for (let count = 0; count < warmups; count++) {
      for (const variant of variants) {
        for (const route of ['explicit', 'neutral']) schedule.push({ variant, route, block: 0, warmup: true });
      }
    }
    if (mode === 'registered') {
      for (let block = 1; block <= 10; block++) {
        const arms = block % 2 ? variants : [...variants].reverse();
        const order = block % 2 ? ['explicit', 'neutral'] : ['neutral', 'explicit'];
        for (const variant of arms) {
          for (const route of order) {
            for (let n = 0; n < 10; n++) schedule.push({ variant, route, block, warmup: false });
          }
        }
      }
    }
    const existing = fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse) : [];
    assert(!existing.length || process.env.NW_RESUME === '1', 'use a fresh output directory or explicitly resume');
    assert(existing.length <= schedule.length, 'too many existing rows');
    for (const [index, row] of existing.entries()) {
      const { variant, route, block, warmup, generated } = row;
      assert.deepEqual({ variant, route, block, warmup, ...(settled ? { generated } : {}) }, schedule[index]);
    }
    for (const [suffix, row] of schedule.slice(existing.length).entries()) {
      if (!browser.isConnected()) {
        fs.writeFileSync(path.join(output, mode + '-stopped.json'), JSON.stringify({
          reason: 'browser disconnected', logged: suffix + existing.length, scheduled: schedule.length,
        }) + '\n');
        break;
      }
      const { variant, route, block, warmup } = row;
      try {
        fs.appendFileSync(file, JSON.stringify(await visit(row)) + '\n');
      } catch (error) {
        if (mode === 'smoke') throw error;
        const failure = { ...(error.raw ?? {}), ...row, attempted: error.attempted ?? false, error: sanitized(error.message) };
        fs.appendFileSync(file, JSON.stringify(failure) + '\n');
        console.error('Navigation failed: ' + JSON.stringify({ ...row, attempted: failure.attempted, error: failure.error }));
      }
      const index = suffix + existing.length;
      if (!warmup && schedule[index + 1]?.block !== block) console.log('Finished balanced block ' + block);
    }
    if (mode === 'settled-smoke') {
      const observed = fs.readFileSync(file, 'utf8').trim().split('\n').map(JSON.parse);
      assert(observed.length === schedule.length && observed.every(row => !row.error), 'incomplete settled smoke');
    }
  } finally {
    await browser.close();
    server.close();
  }
}
main().catch(error => {
  console.error(error);
  server.close();
  process.exitCode = 1;
});
