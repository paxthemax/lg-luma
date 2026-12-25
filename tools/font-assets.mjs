// One-time native font preparation; normal asset builds and TV use are offline.
import fs from 'node:fs/promises';
import path from 'node:path';
import { createHash } from 'node:crypto';

const directory = path.resolve(import.meta.dirname, '../assets/fonts');
const base =
  'https://raw.githubusercontent.com/google/fonts/a85815a42757630ce188fdad368c2dfc444d4773/ofl';
// noto-sans-symbols.ttf is not listed: tools/font-symbols.py derived it from
// notosanssc/NotoSansSC%5Bwght%5D.ttf at this revision.
const files = [
  // Inter has no Hebrew; Noto Sans Hebrew is the Hebrew fallback.
  [
    'noto-sans-hebrew.ttf',
    'notosanshebrew/NotoSansHebrew%5Bwdth,wght%5D.ttf',
    '7ef36a2c3593758cdb622e1bdef4f84523e92fbc3ccc667438dd80ff54c2de88',
  ],
  [
    'noto-hebrew-ofl.txt',
    'notosanshebrew/OFL.txt',
    '9b9fe028b5ba74d231659a1bbaf0ed09b11e759d1ca6a070999e16d151616b47',
  ],
];
await fs.mkdir(directory, { recursive: true });
for (const [name, source, hash] of files) {
  const destination = path.join(directory, name);
  let bytes;
  try {
    bytes = await fs.readFile(destination);
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  if (!bytes) {
    const response = await fetch(`${base}/${source}`, { signal: AbortSignal.timeout(60000) });
    if (!response.ok) throw new Error(`Font download failed: ${response.status}`);
    bytes = Buffer.from(await response.arrayBuffer());
    if (createHash('sha256').update(bytes).digest('hex') !== hash)
      throw new Error(`Font checksum mismatch: ${name}`);
    await fs.writeFile(destination, bytes);
  } else if (createHash('sha256').update(bytes).digest('hex') !== hash) {
    throw new Error(`Bundled font differs from the pinned source: ${name}`);
  }
  console.log(`Bundled native font: ${name}`);
}
