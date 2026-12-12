// The home page's own parts, placed in the default home layout's slots (../index.tsx):
// - HomeActions: the hero's buttons from the front matter `heroActions` (not `hero.actions`, which
//   the default hero draws by itself). An entry with `download: true` is the download button; its
//   `link` is the install page, which the button's menu points to.
// - HomeShot: one picture of the app under the hero (front matter `shot`).
// - HomeShowcase: each feature beside a short video of what it does (front matter `showcase`).
//   Readers start playback from the poster using the video controls.
import { useFrontmatter, useLang, withBase } from '@rspress/core/runtime'
import { renderHtmlOrText } from '@rspress/core/theme-original'
import { HomeMascot } from './HomeMascot'
import { DownloadButton } from './DownloadButton'
import styles from './Home.module.css'

interface Action {
  theme?: 'brand' | 'alt'
  text?: string
  link: string
  download?: boolean
}

// Rspress renders the product name in a span. Keep its hero styles on a real heading.
export function HomeHero() {
  const { frontmatter } = useFrontmatter()
  const { hero, releaseNote, betaLink } = frontmatter as {
    hero: { name: string; text: string; tagline: string }
    releaseNote: string
    betaLink: string
  }
  const lang = useLang()
  return (
    <div className="rp-home-hero">
      <div className="rp-home-hero__container">
        <div className="rp-home-hero__content">
          <h1 className="rp-home-hero__title"><span className="rp-home-hero__title-brand">{hero.name}</span></h1>
          <div className="rp-home-hero__subtitle" {...renderHtmlOrText(hero.text)} />
        </div>
        <p className="rp-home-hero__tagline">{hero.tagline}</p>
        <HomeActions />
        <p className={styles.release}>
          {releaseNote} <a href={withBase(`/${lang}/guide/install`)}>{betaLink}</a>
        </p>
      </div>
      <div className="rp-home-hero__image"><HomeMascot /></div>
    </div>
  )
}

function HomeActions() {
  const { frontmatter } = useFrontmatter()
  const actions = (frontmatter.heroActions as Action[] | undefined) ?? []
  if (!actions.length) return null
  return (
    <div className={styles.actions}>
      {actions.map((action) =>
        action.download ? (
          <DownloadButton key={action.link} install={action.link} />
        ) : (
          <div key={action.link} className={styles.action}>
            <a className={[styles.button, action.theme === 'alt' ? styles.alt : styles.brand].join(' ')} href={withBase(action.link)}>
              {action.text}
            </a>
          </div>
        ),
      )}
    </div>
  )
}

export function HomeShot() {
  const { frontmatter } = useFrontmatter()
  const shot = frontmatter.shot as { src: string; alt: string } | undefined
  if (!shot) return null
  return (
    <div className={styles.shot}>
      <img src={withBase(shot.src)} alt={shot.alt} width={1200} height={850} />
    </div>
  )
}

interface Item {
  id: string
  title: string
  details: string
  link: string
  linkText: string
}

export function HomeShowcase() {
  const { frontmatter } = useFrontmatter()
  const folder = useLang() === 'ja' ? 'ja' : 'en'
  const items = (frontmatter.showcase as Item[] | undefined) ?? []
  const note = frontmatter.showcaseNote as { text: string; link: string; linkText: string } | undefined
  const media = (id: string, ext: string) => withBase(`/motion/${folder}/${id}.${ext}`)

  if (!items.length) return null
  return (
    <section className={styles.showcase}>
      {items.map((item, index) => (
        <article key={item.id} className={[styles.row, index % 2 === 1 && styles.flip].filter(Boolean).join(' ')}>
          <div className={styles.media}>
            <video
              src={media(item.id, 'mp4')}
              poster={media(item.id, 'webp')}
              width={1280}
              height={500}
              muted
              controls
              playsInline
              preload="none"
              disablePictureInPicture
              aria-label={item.title}
            />
          </div>
          <div className={styles.text}>
            <h2>{item.title}</h2>
            <p>{item.details}</p>
            <a className={styles.more} href={withBase(item.link)}>
              {item.linkText}
            </a>
          </div>
        </article>
      ))}
      {note && (
        <p className={styles.note}>
          {note.text} <a href={withBase(note.link)}>{note.linkText}</a>
        </p>
      )}
    </section>
  )
}
