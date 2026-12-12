// The guide's theme: Rspress's default theme with the guide's own parts in its layout slots.
// Parts that pages use in Markdown (Term, CopyText, OsTabs, StepProgress, Needs, FeatureRows,
// PageToc, ManualRedirect) are registered in rspress.config.ts (`markdown.globalComponents`).
import { Head, useLang, usePage, withBase } from '@rspress/core/runtime'
import {
  Layout as BaseLayout,
  Link as BaseLink,
  type LinkProps,
  HomeLayout as BaseHomeLayout,
  HomeBackground,
  HomeFeature,
  HomeFooter,
  type HomeLayoutProps,
} from '@rspress/core/theme-original'
import { useEffect } from 'react'
import { HomeHero, HomeShot, HomeShowcase } from './components/Home'
import { RouteStrip } from './components/RouteStrip'
import { TermTooltip } from './components/TermTooltip'
import { LOCALE_KEY } from './lib/locale'
import './tokens.css'
import './custom.css'

export * from '@rspress/core/theme-original'

// A screenshot in a page is shown at about half its size. Click it, or press Enter on it, to see
// it at full size; a click or Esc closes the larger view. rspress.config.ts marks the pictures with
// data-zoom.
function zoom(image: HTMLImageElement) {
  const dialog = document.createElement('dialog')
  dialog.className = 'shot-zoom'
  dialog.setAttribute('aria-label', image.alt)
  const large = document.createElement('img')
  large.src = image.currentSrc || image.src
  large.alt = image.alt
  dialog.append(large)
  dialog.addEventListener('click', () => dialog.close())
  dialog.addEventListener('close', () => {
    dialog.remove()
    image.focus()
  })
  document.body.append(dialog)
  dialog.showModal()
}

function DocumentListeners() {
  const lang = useLang()
  const { page } = usePage()
  useEffect(() => {
    const sidebar = document.querySelector('.rp-doc-layout__sidebar')
    const outline = document.querySelector('.rp-doc-layout__outline')
    sidebar?.setAttribute('aria-label', lang === 'ja' ? 'ガイドの目次' : 'Guide contents')
    outline?.setAttribute('aria-label', lang === 'ja' ? 'このページの目次' : 'On this page')

    // Only tables that scroll need an extra Tab stop.
    const observer = new ResizeObserver((entries) => {
      for (const { target } of entries) {
        if (target.scrollWidth > target.clientWidth) target.setAttribute('tabindex', '0')
        else target.removeAttribute('tabindex')
      }
    })
    document.querySelectorAll('.rp-table-scroll-container').forEach((table) => observer.observe(table))
    return () => observer.disconnect()
  }, [lang, page.routePath])

  // Rspress 2.1.3 hard-codes the button names and uses different menus at the two breakpoints.
  useEffect(() => {
    const buttons = document.querySelectorAll('.rp-nav-hamburger')
    const sync = () => {
      for (const button of buttons) {
        const expanded = button.classList.contains('rp-nav-hamburger__sm')
          ? button.classList.contains('rp-nav-hamburger--active')
          : !!button.querySelector('.rp-hover-group:not(.rp-hover-group--hidden)')
        button.setAttribute('aria-label', lang === 'ja' ? 'メニュー' : 'Menu')
        button.setAttribute('aria-expanded', String(expanded))
      }
    }
    const observer = new MutationObserver(sync)
    for (const button of buttons) observer.observe(button, { attributes: true, attributeFilter: ['class'], subtree: true })
    sync()
    return () => observer.disconnect()
  }, [lang, page.routePath])

  useEffect(() => {
    const onClick = (event: MouseEvent) => {
      const target = event.target as Element | null
      const image = target?.closest?.('img[data-zoom]')
      if (image) zoom(image as HTMLImageElement)
      // Remember a language picked in the nav's language menu, so / opens it next time.
      const locale = target?.closest?.('a[hreflang="ja"], a[hreflang="en"]')?.getAttribute('hreflang')
      if (locale) {
        try {
          localStorage.setItem(LOCALE_KEY, locale)
        } catch {
          // Storage can be blocked; the browser language decides then.
        }
      }
    }
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as Element | null
      if ((event.key === 'Enter' || event.key === ' ') && target?.matches?.('img[data-zoom]')) {
        event.preventDefault()
        zoom(target as HTMLImageElement)
      }
    }
    document.addEventListener('click', onClick)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('click', onClick)
      document.removeEventListener('keydown', onKey)
    }
  }, [])
  return null
}

const FOOTER = {
  en: {
    message: 'ASTAROT (formerly VRCT-VOX) is an unofficial derivative of VRCT. It is not affiliated with VRChat Inc.',
    copyright: 'MIT License · The original VRCT copyright notice is retained',
    privacy: 'Privacy',
    codeSigning: 'Code signing policy',
    license: 'License and credits',
    links: 'About the guide',
  },
  ja: {
    message: 'ASTAROT（旧名VRCT-VOX）はVRCTの非公式な派生版です。VRChat Inc.とは関係ありません。',
    copyright: 'MIT License · 元のVRCTの著作権表示を保持しています',
    privacy: 'プライバシー',
    codeSigning: 'コード署名のポリシー',
    license: 'ライセンスと謝辞',
    links: 'ガイドについて',
  },
}

function SiteFooter({ home = false }: { home?: boolean }) {
  const lang = useLang() === 'ja' ? 'ja' : 'en'
  const words = FOOTER[lang]
  return (
    <footer className="site-footer">
      <nav aria-label={words.links}>
        <a href={withBase(`/${lang}/guide/privacy`)}>{words.privacy}</a>
        <a href={withBase(`/${lang}/guide/code-signing`)}>{words.codeSigning}</a>
        <a href={withBase(`/${lang}/guide/license`)}>{words.license}</a>
      </nav>
      {home && (
        <>
          <p>{words.message}</p>
          <p>{words.copyright}</p>
        </>
      )}
    </footer>
  )
}

// A guide page's title reads "<page> | ASTAROT", as before the move to Rspress (Rspress joins
// them with " - ").
function PageTitle() {
  const { page } = usePage()
  const doc = page.pageType === 'doc' || page.pageType === 'doc-wide'
  if (!doc || !page.title) return null
  return (
    <Head>
      <title>{`${page.title} | ASTAROT`}</title>
    </Head>
  )
}

function HomeLayout(props: HomeLayoutProps) {
  if (import.meta.env.SSG_MD) return <BaseHomeLayout {...props} />
  return (
    <>
      <HomeBackground />
      <main>
        {props.beforeHero}
        <HomeHero />
        {props.afterHero}
        {props.beforeFeatures}
        <HomeFeature />
      </main>
      {props.afterFeatures}
      <HomeFooter />
    </>
  )
}

export function Layout() {
  return (
    <BaseLayout
      HomeLayout={HomeLayout}
      afterHero={<HomeShot />}
      // The features, each beside a short video of what it does (front matter `showcase`).
      beforeFeatures={<HomeShowcase />}
      afterFeatures={<SiteFooter home />}
      afterDocFooter={<SiteFooter />}
      // Feature pages open with their part of the voice and text route (front matter `route`).
      beforeDocContent={<RouteStrip />}
      bottom={
        <>
          {/* The one bubble that every <Term> in the page shares. */}
          <TermTooltip />
          <DocumentListeners />
          <PageTitle />
        </>
      }
    />
  )
}

// The language picker needs its own locale for the 404 page, but has no article translations.
export function Link(props: LinkProps) {
  return props.hrefLang === 'mul' ? null : <BaseLink {...props} />
}
