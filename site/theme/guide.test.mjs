// Run with node --test theme/guide.test.mjs after building the guide.
import assert from 'node:assert/strict'
import { readFile, readdir } from 'node:fs/promises'
import { test } from 'node:test'

for (const lang of ['en', 'ja']) {
  const root = new URL(`../dist/${lang}/`, import.meta.url)

  test(`${lang} home has a heading and lets the reader start each video`, async () => {
    const html = await readFile(new URL('index.html', root), 'utf8')
    assert.match(html, /<main>[\s\S]*<h1\b[^>]*>.*ASTAROT.*<\/h1>/)
    const videos = html.match(/<video\b[^>]*>/g)
    assert.ok(videos?.length)
    for (const video of videos) {
      assert.match(video, /\bcontrols\b/)
      for (const attribute of ['src', 'poster']) {
        const path = video.match(new RegExp(` ${attribute}="/astarot/(motion/[^"]+)"`))?.[1]
        assert.ok(path, video)
        assert.ok((await readFile(new URL(`../${path}`, root))).length, path)
      }
      assert.doesNotMatch(video, /\bautoplay\b/i)
    }
  })

  test(`${lang} pages link to published translations and identify their own URL`, async () => {
    for (const file of await readdir(root, { recursive: true })) {
      if (!file.endsWith('.html')) continue
      const html = await readFile(new URL(file, root), 'utf8')
      assert.doesNotMatch(html, /<a\b[^>]*hreflang="mul"/, file)
      const path = file.replaceAll('\\', '/').replace(/index\.html$/, '').replace(/\.html$/, '')
      const url = `https://kein5.github.io/astarot/${lang}/${path}`
      assert.ok(html.includes(`rel="canonical" href="${url}"`), file)
      assert.match(html, /<meta name="description" content="[^"]+"/, file)
    }
  })
}
