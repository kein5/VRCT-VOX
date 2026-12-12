// After building the site, run node --test site/theme/download-focus.test.mjs
// with the repository's Playwright and Chromium installed.
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { chromium, expect } from '@playwright/test'
import { LATEST_API, RELEASES_URL } from './lib/releases.mjs'

test('loading downloads preserves the selected link until the menu reopens', async (t) => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64)' })
  const base = 'https://example.test/astarot/'
  const ready = Promise.withResolvers()
  const requested = page.waitForRequest(LATEST_API)
  await page.route(base + '**', (route) => {
    const path = route.request().url().slice(base.length).replace(/\/$/, '/index.html')
    return route.fulfill({ path: fileURLToPath(new URL('../dist/' + path, import.meta.url)) })
  })
  await page.route(LATEST_API, async (route) => {
    await ready.promise
    const name = 'ASTAROT-linux-x64.AppImage'
    await route.fulfill({ json: { assets: [{ name, browser_download_url: `${RELEASES_URL}/download/v1/${name}` }] } })
  })

  await page.goto(base + 'en/')
  await requested
  const toggle = page.locator('button[aria-haspopup="menu"]')
  const install = page.locator('[role="menuitem"][href$="/guide/install"]')
  const recommended = page.locator('[role="menuitem"][data-recommended="true"]')
  await toggle.press('ArrowDown')
  await expect(install).toBeFocused()
  await page.keyboard.press('ArrowDown')
  const versions = page.locator(`[role="menuitem"][href="${RELEASES_URL}"]`)
  await expect(versions).toBeFocused()
  ready.resolve()
  await recommended.waitFor()
  await expect(versions).toBeFocused()
  await page.keyboard.press('Escape')
  await toggle.press('ArrowDown')
  await expect(recommended).toBeFocused()
})
