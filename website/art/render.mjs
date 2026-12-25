// Draws the website's own pictures into img/: the clouds, the balloon by
// day and as a lantern, and floon's icon. They are kept in git; run this
// again only after changing them:
//
//     node website/art/render.mjs [name ...]
//
// The balloon is the page's own (src/parts/balloon.js.html), so the still
// that shows before it, or in its place, is the same picture. Needs
// google-chrome; it draws without a graphics card.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open } from './chrome.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const save = (name, data) => { writeFileSync(join(HERE, '..', 'img', `${name}.webp`), Buffer.from(data, 'base64')); console.log(name, `${Math.round(data.length * 3 / 4096)} KB`); };

// Chrome keeps a picture's transparency without loss, which is most of a
// cloud's size; soft as they are, they lose nothing one can see.
const slim = (name) => console.log(name, execFileSync('python3', [join(HERE, 'slim.py'), join(HERE, '..', 'img', `${name}.webp`)], { encoding: 'utf8' }).trim());

const SUN = [-0.5, 0.8, 0.35];
const DAY = { lit: [1, 0.988, 0.972], shade: [0.97, 0.735, 0.655], sun: SUN };
// By the light of the moon.
const NIGHT = { lit: [0.27, 0.245, 0.34], shade: [0.085, 0.07, 0.10], sun: SUN };
const BANK = [[-3.5, -0.75, 0, 0.6], [-2.9, -0.5, 0, 0.62], [-2.2, -0.72, 0.1, 0.62], [-1.6, -0.62, 0, 0.56], [-0.95, -0.85, 0, 0.6], [-0.3, -0.92, 0, 0.55],
  [0.4, -0.86, 0, 0.6], [1.05, -0.7, 0, 0.56], [1.7, -0.6, 0.1, 0.62], [2.35, -0.42, 0, 0.66], [3, -0.6, 0, 0.6], [3.55, -0.78, 0, 0.55]];

const CLOUDS = {
  'cloud-1': { ...DAY, width: 1200, height: 520, seed: 3.1, blobs: [[-1.35, -0.35, 0, 0.34], [-0.75, -0.18, 0, 0.5], [-0.1, 0.02, 0, 0.6], [0.6, -0.12, 0, 0.52], [1.2, -0.32, 0, 0.36], [0.25, -0.35, 0.3, 0.4], [-0.5, -0.4, 0.3, 0.36]] },
  'cloud-2': { ...DAY, width: 1000, height: 380, seed: 11.7, blobs: [[-1.5, -0.3, 0, 0.32], [-0.8, -0.05, 0, 0.5], [0, -0.22, 0.1, 0.48], [0.8, -0.3, 0, 0.42], [1.5, -0.38, 0, 0.3]] },
  'cloud-bank': { ...DAY, quality: 0.6, width: 2200, height: 588, seed: 5.3, blobs: BANK },
  'cloud-night': { ...NIGHT, quality: 0.6, width: 1800, height: 482, seed: 21.4, blobs: BANK.map(([x, y, z, r]) => [-x, y - 0.06, z, r]) },
};

const wanted = process.argv.slice(2);
const pages = [];
const page = async (file) => { const it = await open(`file://${file}`); pages.push(it); return it; };

const work = Object.entries(CLOUDS).filter(([name]) => !wanted.length || wanted.includes(name))
  .map(async ([name, cloud]) => { save(name, await (await page(join(HERE, 'clouds.html'))).run(`cloud(${JSON.stringify(cloud)})`)); slim(name); });

if (!wanted.length || wanted.some((name) => ['balloon', 'lantern', 'icon', 'touch'].includes(name))) work.push((async () => {
  const file = join(HERE, 'balloon.tmp.html');
  writeFileSync(file, `<body>${readFileSync(join(HERE, '../src/parts/balloon.js.html'), 'utf8')}`);
  const it = await page(file);
  save('balloon', await it.run(`(() => { const c = document.createElement('canvas'); c.width = 648; c.height = 744; drawBalloon(c, { keep: true })(); return c.toDataURL('image/webp', .92).split(',')[1]; })()`));
  save('lantern', await it.run(`(() => { const c = document.createElement('canvas'); c.width = 648; c.height = 744; drawBalloon(c, { keep: true, glow: 1 })(); return c.toDataURL('image/webp', .92).split(',')[1]; })()`));
  // The icon: the balloon in front of a small piece of its sky.
  save('icon', await it.run(`(() => {
    const S = 256, c = document.createElement('canvas'); c.width = c.height = S; const x = c.getContext('2d');
    x.beginPath(); const h = S / 2; // A squircle.
    for (let i = 0; i <= 360; i++) { const a = i * Math.PI / 180, k = (v) => Math.sign(v) * Math.abs(v) ** (2 / 5); x.lineTo(h + (h - 1) * k(Math.cos(a)), h + (h - 1) * k(Math.sin(a))); }
    x.closePath(); x.save(); x.clip();
    const sky = x.createLinearGradient(0, 0, 0, S); sky.addColorStop(0, '#FFFDFB'); sky.addColorStop(.55, '#FFEDE3'); sky.addColorStop(1, '#FFC9B2'); x.fillStyle = sky; x.fillRect(0, 0, S, S);
    const b = document.createElement('canvas'); b.width = 324; b.height = 372; drawBalloon(b, { keep: true })();
    x.shadowColor = 'rgba(190,70,40,.38)'; x.shadowBlur = 20; x.shadowOffsetY = 10; x.drawImage(b, h - 86, 28, 172, 172 * 372 / 324); x.restore();
    x.lineWidth = 3; const rim = x.createLinearGradient(0, 0, 0, S); rim.addColorStop(0, 'rgba(255,255,255,1)'); rim.addColorStop(1, 'rgba(214,110,80,.35)'); x.strokeStyle = rim; x.stroke();
    return c.toDataURL('image/webp', .92).split(',')[1];
  })()`));
  // The icon on a phone's home screen, all of the square: iOS rounds it.
  const touch = await it.run(`(() => {
    const S = 180, c = document.createElement('canvas'); c.width = c.height = S; const x = c.getContext('2d');
    const sky = x.createLinearGradient(0, 0, 0, S); sky.addColorStop(0, '#FFFDFB'); sky.addColorStop(.55, '#FFEDE3'); sky.addColorStop(1, '#FFC9B2'); x.fillStyle = sky; x.fillRect(0, 0, S, S);
    const b = document.createElement('canvas'); b.width = 324; b.height = 372; drawBalloon(b, { keep: true })();
    x.imageSmoothingQuality = 'high'; x.shadowColor = 'rgba(190,70,40,.38)'; x.shadowBlur = 14; x.shadowOffsetY = 7; x.drawImage(b, S / 2 - 61, 20, 122, 122 * 372 / 324);
    return c.toDataURL('image/png').split(',')[1];
  })()`);
  writeFileSync(join(HERE, '..', 'apple-touch-icon.png'), Buffer.from(touch, 'base64'));
  console.log('apple-touch-icon.png');
  rmSync(file);
})());

await Promise.all(work);
for (const it of pages) it.close();
setTimeout(() => process.exit(0), 500);
