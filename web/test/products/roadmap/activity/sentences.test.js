import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { AVAILABLE_LOCALES } from '../../../../src/platform/i18n/index.js';

const script = fileURLToPath(new URL('./sentences.mjs', import.meta.url));

// The text beside this test is each language as it was read and accepted: read a changed line aloud before you accept it.
for (const locale of AVAILABLE_LOCALES) {
  test(`${locale}: an act tells every change or its number, by its agent's name and with nobody to name`, async () => {
    const { stdout } = await promisify(execFile)(process.execPath, [script, locale]);
    assert.equal(stdout, fs.readFileSync(new URL(`./sentences/${locale}.txt`, import.meta.url), 'utf8'));
  });
}
