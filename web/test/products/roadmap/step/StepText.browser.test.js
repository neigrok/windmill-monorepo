import assert from 'node:assert/strict';
import { hostTest, openHost, startRoadmapHost } from '../skillTreeViewHost.js';
import { sourceSegments } from '../../../../src/products/roadmap/markdown/markdown.js';

startRoadmapHost();

const DESCRIPTION = 'Before you leave, **watch the water**.\n\n## What to look for\n- Dark patches: a gust\n- Flat water: a lull\n\n'
  + 'Read the [field guide](https://example.com/wind) and then [Leave the dock](?step=dock).';

// The step page open on Read the wind, its description written in Markdown.
async function openWithText(options, description = DESCRIPTION) {
  const opened = await openHost({ shell: true, ...options });
  await opened.page.evaluate((text) => {
    window.session.dispatch({ kind: 'EditNode', id: 'wind', description: text });
    window.scene.activate('wind');
  }, description);
  await opened.page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  return opened;
}

for (const width of [1440, 390]) {
  hostTest(`the description reads as Markdown at ${width}px: its heading, list, strong words and links at the text's size`, async () => {
    const { page, errors } = await openWithText({ width });
    try {
      const read = await page.locator('.st-step-prose').evaluate((prose) => {
        const size = (selector) => {
          const style = getComputedStyle(prose.querySelector(selector));
          return `${Math.round(parseFloat(style.fontSize))}px/${Math.round(parseFloat(style.lineHeight))}px`;
        };
        return {
          parts: [...prose.children].map((part) => `${part.tagName.toLowerCase()} ${part.textContent}`),
          sizes: [size('p'), size('h3')],
          strong: prose.querySelector('strong').textContent,
          web: [prose.querySelector('a').getAttribute('href'), prose.querySelector('a').target, prose.querySelector('a').rel],
          step: prose.querySelector('button.md-step-link').textContent,
        };
      });
      assert.deepEqual(read, {
        parts: ['p Before you leave, watch the water.', 'h3 What to look for', 'ul Dark patches: a gustFlat water: a lull',
          'p Read the field guide and then Leave the dock.'],
        sizes: width < 744 ? ['16px/26px', '18px/26px'] : ['17px/28px', '20px/28px'],
        strong: 'watch the water',
        web: ['https://example.com/wind', '_blank', 'noopener noreferrer'],
        step: 'Leave the dock',
      });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('a ?step= link in the text opens its step as a link, a press on a link never starts editing, and Back returns', async () => {
  const { page, errors } = await openWithText({ width: 1440 });
  try {
    await page.context().route('https://example.com/**', (route) => route.fulfill({ body: 'elsewhere' }));
    const popup = page.context().waitForEvent('page');
    await page.locator('.st-step-prose a').click();
    await (await popup).close();
    assert.equal(await page.locator('.st-source-field').count(), 0);
    await page.locator('.st-step-prose').getByRole('button', { name: 'Leave the dock', exact: true }).click();
    await page.getByRole('article', { name: 'Leave the dock', exact: true }).waitFor();
    assert.equal(await page.locator('.st-source-field').count(), 0);
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_board_step_open').map(({ props }) => props.door).slice(-1)), ['link']);
    await page.locator('.st-step-back').click();
    await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
    await page.locator('.st-step-prose h3').click();
    await page.getByRole('textbox', { name: 'Description', exact: true }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('the source in place draws its Markdown markers in secondary ink behind a clear native field', async () => {
  const { page, errors } = await openWithText({ width: 1440 });
  try {
    await page.locator('.st-step-prose h3').click();
    const field = page.getByRole('textbox', { name: 'Description', exact: true });
    await field.waitFor();
    const drawn = await page.locator('.st-source-field').evaluate((frame) => {
      const words = frame.querySelector('.st-source-field-words');
      const ink = (name) => {
        const probe = document.createElement('i');
        probe.style.color = `var(${name})`;
        frame.append(probe);
        const color = getComputedStyle(probe).color;
        probe.remove();
        return color;
      };
      const rule = [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]).find((each) => each.selectorText === '::highlight(st-source-marker)');
      return {
        words: [words.childNodes.length, words.textContent],
        markers: [...CSS.highlights.get('st-source-marker')].map((range) => range.toString()),
        inks: [getComputedStyle(words).color === ink('--text-primary'), rule?.style.color],
        field: [getComputedStyle(frame.querySelector('textarea')).color, getComputedStyle(frame.querySelector('textarea')).caretColor === ink('--text-primary')],
        hidden: words.getAttribute('aria-hidden'),
      };
    });
    assert.deepEqual(drawn, {
      words: [1, DESCRIPTION],
      markers: sourceSegments(DESCRIPTION).filter(({ marker }) => marker).map(({ text }) => text),
      inks: [true, 'var(--text-secondary)'],
      field: ['rgba(0, 0, 0, 0)', true],
      hidden: 'true',
    });
    await field.press('End');
    await field.pressSequentially(' **More**');
    assert.deepEqual(await page.evaluate(() => [...CSS.highlights.get('st-source-marker')].map((range) => range.toString()).slice(-2)), ['**', '**']);
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await field.waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => CSS.highlights.get('st-source-marker').size), 0);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

// The words behind the field stand glyph for glyph under the field's own: drawn once by each alone, in one ink, the two
// pictures are the same.
const ALIGNED = '## A heading that runs long enough to wrap onto a second line in the column\r\n'
  + 'Pneumonoultramicroscopicsilicovolcanoconiosis'.repeat(3) + '\r\n\r\n'
  + '- An item with **strong words** and `code` in it, and [a link](https://example.com/a) at its end\n'
  + '\tTabbed line, trailing spaces   \n> A quote\n';
for (const width of [1440, 390]) {
  hostTest(`the source's words stand under the field glyph for glyph at ${width}px, through wrapping, a long word and CRLF`, async () => {
    const { page, errors } = await openWithText({ width }, ALIGNED);
    try {
      await page.locator('.st-step-pencil').first().evaluate((pencil) => pencil.click());
      const field = page.getByRole('textbox', { name: 'Description', exact: true });
      await field.waitFor();
      await field.evaluate((textarea) => { textarea.spellcheck = false; textarea.blur(); });
      const body = await page.locator('.st-source-field-body').evaluate((node) => {
        node.scrollIntoView({ block: 'center' });
        const box = node.getBoundingClientRect();
        return { x: Math.floor(box.left), y: Math.floor(box.top), width: Math.ceil(box.width), height: Math.ceil(box.height) };
      });
      const picture = async (css) => {
        await page.evaluate((rules) => {
          let style = document.getElementById('aligned-probe');
          if (!style) {
            style = document.createElement('style');
            style.id = 'aligned-probe';
            document.head.append(style);
          }
          style.textContent = rules;
        }, css);
        return (await page.screenshot({ clip: body, animations: 'disabled', caret: 'hide' })).toString('base64');
      };
      const words = await picture('.st-source-field-words, ::highlight(st-source-marker) { color: #000 !important; }');
      const own = await picture('.st-source-field-words { visibility: hidden !important; } .st-source-field-text { color: #000 !important; }');
      if (process.env.WM_ALIGN_SHOTS) {
        const { writeFileSync } = await import('node:fs');
        writeFileSync(`${process.env.WM_ALIGN_SHOTS}/words-${width}.png`, Buffer.from(words, 'base64'));
        writeFileSync(`${process.env.WM_ALIGN_SHOTS}/own-${width}.png`, Buffer.from(own, 'base64'));
      }
      const compared = await page.evaluate(async ([a, b]) => {
        const read = async (data) => {
          const image = new Image();
          image.src = `data:image/png;base64,${data}`;
          await image.decode();
          const canvas = new OffscreenCanvas(image.width, image.height);
          const context = canvas.getContext('2d');
          context.drawImage(image, 0, 0);
          return context.getImageData(0, 0, image.width, image.height);
        };
        const [x, y] = await Promise.all([read(a), read(b)]);
        let inked = 0;
        let apart = 0;
        // The field clips its glyphs to its box, and the words behind it do not: the outermost columns are left out.
        for (let at = 0; at < x.data.length; at += 4) {
          const column = (at / 4) % x.width;
          if (column === 0 || column === x.width - 1) continue;
          if (x.data[at] < 128) inked += 1;
          if (Math.abs(x.data[at] - y.data[at]) + Math.abs(x.data[at + 1] - y.data[at + 1]) + Math.abs(x.data[at + 2] - y.data[at + 2]) > 48) apart += 1;
        }
        return { inked, apart };
      }, [words, own]);
      const lines = await field.evaluate((textarea) => Math.round(textarea.getBoundingClientRect().height / parseFloat(getComputedStyle(textarea).lineHeight)));
      assert.ok(compared.inked > 2000, `the words are drawn (${compared.inked} inked pixels)`);
      assert.equal(compared.apart, 0, `${compared.apart} pixels differ between the words and the field's own glyphs`);
      assert.ok(lines >= 8, `the text wraps (${lines} lines)`);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('one ⌘Z after typing a run of words in the source takes the whole run back, and the words behind follow', async () => {
  const { page, errors } = await openWithText({ width: 1440 }, 'Alpha omega.');
  try {
    await page.locator('.st-step-prose p').click();
    const field = page.getByRole('textbox', { name: 'Description', exact: true });
    await field.press('End');
    await field.pressSequentially(' typed words');
    assert.equal(await field.inputValue(), 'Alpha omega. typed words');
    await field.press('ControlOrMeta+z');
    assert.deepEqual([await field.inputValue(), await page.locator('.st-source-field-words').textContent()], ['Alpha omega.', 'Alpha omega.']);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('a note written and still open is asked about as the page or the document leaves: Keep editing returns to it, Discard drops it', async () => {
  const { page, errors } = await openWithText({ width: 1440 });
  try {
    await page.getByRole('button', { name: 'Add note', exact: true }).click();
    const field = page.getByRole('textbox', { name: 'Note', exact: true });
    await field.pressSequentially('Ask about the gusts');
    let unload = null;
    page.once('dialog', async (dialog) => { unload = dialog.type(); await dialog.dismiss(); });
    await page.reload().catch(() => {});
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') !== null || true);
    assert.equal(unload, 'beforeunload');
    assert.equal(await field.inputValue(), 'Ask about the gusts');
    await page.goBack();
    const question = page.getByRole('dialog', { name: 'Discard this draft?' });
    await question.waitFor();
    await question.getByRole('button', { name: 'Keep editing', exact: true }).click();
    await question.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Note');
    assert.equal(await field.inputValue(), 'Ask about the gusts');
    await page.goBack();
    await question.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_board_workspace').map(({ props }) => props.action)),
      ['noteGuard', 'noteKeep', 'noteGuard', 'noteDiscard']);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
