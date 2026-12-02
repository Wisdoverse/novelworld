const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const frontend = process.argv[2];
assert(frontend);
function change(file, edit) {
  const target = path.join(frontend, file);
  fs.writeFileSync(target, edit(fs.readFileSync(target, 'utf8')));
}
function replace(source, original, changed) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, changed);
}

change('src/app/App.tsx', source => replace(
  replace(source, "import('@/pages/reader')", 'measureReaderImport()'),
  'const HomePage',
  `function measureReaderImport() {
  performance.mark('nw760:import-start');
  return import('@/pages/reader').then(module => {
    performance.mark('nw760:import-resolved');
    return module;
  });
}

const HomePage`,
));
change('src/pages/reader/ui/ReaderPage.tsx', source => replace(source, 'export function ReaderPage() {',
  `export function ReaderPage() {
  useLayoutEffect(() => { performance.mark('nw760:reader-commit'); }, []);`));
