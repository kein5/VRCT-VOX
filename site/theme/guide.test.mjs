// Run with node --test theme/guide.test.mjs after building the guide.
import assert from 'node:assert/strict'
import { access, readFile, readdir } from 'node:fs/promises'
import { test } from 'node:test'

const site = 'https://kein5.github.io/astarot/'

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
    const other = lang === 'en' ? 'ja' : 'en'
    for (const file of await readdir(root, { recursive: true })) {
      if (!file.endsWith('.html')) continue
      const html = await readFile(new URL(file, root), 'utf8')
      assert.doesNotMatch(html, /<a\b[^>]*hreflang="mul"/, file)
      const relative = file.replaceAll('\\', '/')
      await access(new URL(`../${other}/${relative}`, root))
      const path = relative.replace(/index\.html$/, '').replace(/\.html$/, '')
      const url = `${site}${lang}/${path}`
      const alternate = `${site}${other}/${path}`
      assert.ok(
        html.includes(`rel="alternate" hreflang="${other}" href="${alternate}"`),
        `${url} should link to ${alternate}`,
      )
      assert.ok(html.includes(`rel="canonical" href="${url}"`), file)
      assert.match(html, /<meta name="description" content="[^"]+"/, file)
    }
  })
}
