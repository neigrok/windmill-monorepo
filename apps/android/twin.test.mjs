import { strict as assert } from 'node:assert';
import { test } from 'node:test';
import { deflateSync } from 'node:zlib';

import { Addressed, code, profile, strangeInFiles, strangeInManifest, strangeInRules, strangeInTable, table, tree } from './twin.mjs';

const RELEASE = { services: 'https://windmill.example', reports: 'https://key@reports.example/1' };
const CABLE = { services: 'http://127.0.0.1:1000', reports: 'http://probe@127.0.0.1:2000/1' };

// A class as dexdump tells of it, with methods of these instructions.
const told = (name, methods) =>
  [
    'Class #0            -',
    `  Class descriptor  : '${name}'`,
    '  Direct methods    -',
    ...Object.entries(methods).flatMap(([method, lines]) => [
      `    #0              : (in ${name})`,
      `      name          : '${method.slice(0, method.indexOf('('))}'`,
      `      type          : '${method.slice(method.indexOf('('))}'`,
      '      code          -',
      `      registers     : ${lines.length}`,
      `0000a0:                                        |[0000a0] ${method}`,
      ...lines.map((line, at) => `0000a${at}: 7010 6d43 0000                         |000${at}: ${line}`),
    ]),
    '  source_file_idx   : 16176',
  ].join('\n');

// An app of these addresses, whose shrinker calls its network Lnet;.
const app = ({ services, reports, made = [], network = '()V', other = ['return-void'] }) =>
  code(
    [
      told('Lworks/windmill/app/WindmillApplication;', {
        '<init>()V': [...made, 'return-void'],
        'onCreate()V': [`const-string v1, "${reports}" // string@0005`, ...other],
      }),
      told('Lnet;', { [`<init>${network}`]: ['return-void'], 'ask()V': [`const-string v0, "${services}" // string@0001`] }),
    ].join('\n'),
    Buffer.alloc(0),
  );
const release = app(RELEASE);
const plain = [`const-string v2, "${CABLE.services}" // string@0002`, 'const-string v2, "127.0.0.1" // string@0003', 'if-eqz v0, 002a // +0011'];
const addressed = new Addressed({ release: RELEASE, cable: CABLE }, () => 'net');

test('a twin whose code differs in its two addresses is the release', () => {
  const twin = app({ ...CABLE, made: plain, network: '(Ljava/util/List;)V' });

  assert.deepEqual(addressed.strangeInCode(release, twin), []);
  assert.deepEqual(addressed.differs(release, twin), ['+ const-string v, "whom the app speaks to"', '+ const-string v, "127.0.0.1"', '+ if-eqz v']);
});

test('an address that stands in the wrong build is named', () => {
  const reports = 'Lworks/windmill/app/WindmillApplication;.onCreate()V: ';

  assert.deepEqual(addressed.strangeInCode(release, app({ ...CABLE, reports: RELEASE.reports })), [
    `${reports}- const-string v1, "whom it tells what fails"`,
    `${reports}+ const-string v1, "${RELEASE.reports}"`,
  ]);
  assert.deepEqual(addressed.strangeInCode(release, app({ ...CABLE, services: RELEASE.services })), [
    'Lnet;.ask()V: - const-string v0, "whom the app speaks to"',
    `Lnet;.ask()V: + const-string v0, "${RELEASE.services}"`,
  ]);
  assert.deepEqual(addressed.strangeInCode(app({ ...RELEASE, reports: '' }), app(CABLE)), [
    'the release was built without windmill.sentryDsn, so it holds no reporter and is not the app that goes out',
  ]);
});

test('whatever else differs in the code is named with its method', () => {
  const twin = app({ ...CABLE, made: [...plain, 'const-string v3, "development" // string@0004'], other: ['const/4 v0, #int 1 // #1', 'return-void'] });
  twin.set('Lmore;', []);
  twin.delete('Lnet;.ask()V');

  assert.deepEqual(addressed.strangeInCode(release, twin), [
    'Lworks/windmill/app/WindmillApplication;.onCreate()V: + const/4 v0, #int 1 // #1',
    '- Lnet;.ask()V',
    '+ Lmore;',
    'the words of what takes the address: + "development"',
  ]);
});

test('an order of the same instructions counts, and so does a table within a method', () => {
  const dex = Buffer.from('00010203', 'hex');
  const table = (place) => `${place}: 0001                                   |0000: array-data (1 units)`;
  const method = ["  Class descriptor  : 'Lbig;'", "      name          : 'task'", "      type          : '()V'"];
  const first = new Map([...release, ...code([...method, table('000000')].join('\n'), dex)]);
  const second = new Map([...app(CABLE), ...code([...method, table('000002')].join('\n'), dex)]);
  const there = app({ ...RELEASE, other: ['nop', 'return-void'] });
  const back = app({ ...CABLE, other: ['return-void', 'nop'] });

  assert.deepEqual(addressed.strangeInCode(first, second), ['Lbig;.task()V: - array-data (1 units) 0001', 'Lbig;.task()V: + array-data (1 units) 0203']);
  assert.deepEqual(addressed.strangeInCode(there, back), ['Lworks/windmill/app/WindmillApplication;.onCreate()V: the same lines in another order']);
});

test('the manifest and the table have the rules for plain HTTP and nothing else more', () => {
  const resources = (...names) =>
    table(['  type xml id=13 entryCount=6', ...names.flatMap((name, at) => [`    resource 0x7f13000${at} xml/${name}`, `      () (file) res/${name}.xml type=XML`])].join('\n'));
  const manifest = (own, rules) =>
    [
      'E: application (line=30)',
      ...(rules ? [`  A: http://schemas.android.com/apk/res/android:networkSecurityConfig(0x01010527)=@${rules}`] : []),
      `  A: http://schemas.android.com/apk/res/android:resource(0x01010025)=@${own}`,
    ].join('\n');

  const ofRelease = resources('shortcuts');
  const ofTwin = resources('network_security_config', 'shortcuts');
  const own = tree(manifest('0x7f130000'), ofRelease.names);
  const twins = tree(manifest('0x7f130001', '0x7f130000'), ofTwin.names);
  assert.equal(ofTwin.rules, 'res/network_security_config.xml');
  assert.deepEqual([strangeInTable(ofRelease, ofTwin), strangeInManifest(own, twins)], [[], []]);

  assert.deepEqual(strangeInTable(ofRelease, resources('network_security_config', 'shortcuts', 'small')), ['+ resource xml/small', '+ () (file) res/small.xml type=XML']);
  assert.deepEqual(strangeInManifest(own, own), [
    '- A: http://schemas.android.com/apk/res/android:networkSecurityConfig(0x01010527)=@xml/network_security_config, which plain HTTP needs',
  ]);
  assert.deepEqual(strangeInManifest(own, [...twins, 'E: profileable']), ['+ E: profileable']);
});

test('plain HTTP is for this machine alone', () => {
  const rules = (host) =>
    tree(
      `E: network-security-config (line=2)\n E: domain-config (line=3)\n  A: cleartextTrafficPermitted=true\n   E: domain (line=4)\n    A: includeSubdomains=false\n     T: '${host}'\n`,
      new Map(),
    );

  assert.deepEqual(strangeInRules(rules('127.0.0.1')), []);
  assert.deepEqual(strangeInRules(rules('windmill.example')), ["- T: '127.0.0.1'", "+ T: 'windmill.example'"]);
  assert.equal(strangeInRules([]).length, 6);
});

test('every other file is the same to the byte and packed alike', () => {
  const files = (listed, ...entries) => new Map(entries.map(([name, bytes]) => [name, { listed, bytes: Buffer.from(bytes) }]));
  const ofRelease = files('stor', ['lib/library.so', 'one'], ['classes.dex', 'one'], ['res/a.xml', 'one']);

  const same = files('stor', ['lib/library.so', 'one'], ['classes.dex', 'two'], ['res/a.xml', 'one'], ['res/rules.xml', 'one']);
  assert.deepEqual(strangeInFiles(ofRelease, same, ['classes.dex', 'res/rules.xml']), []);

  const other = files('stor', ['lib/library.so', 'two'], ['classes.dex', 'two'], ['res/rules.xml', 'one']);
  assert.deepEqual(strangeInFiles(ofRelease, other, ['classes.dex']), ['other bytes in lib/library.so', '- res/a.xml', '+ res/rules.xml']);
  assert.deepEqual(strangeInFiles(ofRelease, files('defN', ...[...ofRelease].map(([name, { bytes }]) => [name, bytes])), []).length, 3);
});

test('the profile may name another sum of the code and no other method', () => {
  const made = (sums, methods) => {
    const heads = sums.map((sum) => Buffer.from(`0b004009ac830000${sum}529a0000${Buffer.from('classes.dex').toString('hex')}`, 'hex'));
    const head = Buffer.alloc(17);
    head[8] = sums.length;
    return profile(Buffer.concat([head, deflateSync(Buffer.concat([...heads, Buffer.from(methods, 'hex')]))]));
  };

  assert.deepEqual(made(['11111111', '22222222'], '0102'), made(['33333333', '44444444'], '0102'));
  assert.notDeepEqual(made(['11111111'], '0102'), made(['11111111'], '0103'));
});
