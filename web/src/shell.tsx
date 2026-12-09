import { useQuery } from '@tanstack/react-query'
import { Link, Outlet, useNavigate } from '@tanstack/react-router'
import { useEffect } from 'react'
import { api, queryClient, sessionQuery, useFailure } from './api'
import { adoptLocale, LOCALES, setLocale, useTr } from './i18n'
import { Icon } from './ui'

/** The layout: header (brand, navigation, language, theme), the page and the footer. */
export function Shell() {
  const { t } = useTr()
  const session = useQuery(sessionQuery).data
  const failure = useFailure()
  useEffect(() => {
    if (session?.user) adoptLocale(session.user.locale)
  }, [session])
  return (
    <div className="frame">
      <header className="top">
        <Link className="brand" to="/">
          <span className="logo" aria-hidden="true" />
          <span className="word">
            <b>chat</b>ice
          </span>
        </Link>
        <span className="crumb">{t('app.tagline')}</span>
        <nav className="links" aria-label={t('app.title')}>
          {session?.user ? <UserNav /> : session?.admin ? <AdminNav /> : null}
        </nav>
        <div className="controls">
          <Languages />
          <ThemeToggle />
        </div>
      </header>
      <main>
        {failure && (
          <p className="error" role="alert">
            ✗ {failure}
          </p>
        )}
        <Outlet />
      </main>
      <footer className="foot">
        <span>
          {t('app.title')} · {t('app.tagline')}
        </span>
        <span>v0.1</span>
      </footer>
    </div>
  )
}

function useLogout(to: '/login' | '/admin/login') {
  const navigate = useNavigate()
  return async () => {
    await api('/logout', { method: 'POST' })
    queryClient.clear()
    await navigate({ to })
  }
}

function UserNav() {
  const { t } = useTr()
  const logout = useLogout('/login')
  // A link in the "more" menu closes it.
  const close = (e: React.MouseEvent) => (e.currentTarget.closest('[popover]') as HTMLElement | null)?.hidePopover()
  return (
    <>
      <Link to="/" activeOptions={{ exact: true }}>
        {t('nav.home')}
      </Link>
      <Link to="/transactions">{t('nav.ledger')}</Link>
      <Link to="/shopping">{t('nav.shopping')}</Link>
      <Link to="/cards">{t('nav.cards')}</Link>
      <Link to="/pots">{t('nav.pots')}</Link>
      <button type="button" className="linkish more-btn" popoverTarget="more-menu">
        {t('nav.more')} <Icon name="down" />
      </button>
      <div id="more-menu" className="more-menu" popover="auto">
        <Link to="/balance" onClick={close}>
          {t('nav.balance')}
        </Link>
        <Link to="/fixed" onClick={close}>
          {t('nav.fixed')}
        </Link>
        <Link to="/wishes" onClick={close}>
          {t('nav.wishes')}
        </Link>
        <Link to="/profile" onClick={close}>
          {t('nav.profile')}
        </Link>
        <form>
          <button type="button" className="linkish" onClick={logout}>
            {t('nav.logout')}
          </button>
        </form>
      </div>
    </>
  )
}

function AdminNav() {
  const { t } = useTr()
  const logout = useLogout('/admin/login')
  return (
    <>
      <Link to="/admin">{t('nav.admin')}</Link>
      <button type="button" className="linkish" onClick={logout}>
        {t('nav.logout')}
      </button>
    </>
  )
}

function Languages() {
  const { t, locale } = useTr()
  return (
    <nav className="lang" aria-label={t('nav.language')}>
      {LOCALES.map((l, i) => (
        <span key={l} style={{ display: 'contents' }}>
          {i > 0 && <span aria-hidden="true">|</span>}
          <a
            href={location.pathname + location.search}
            hrefLang={l}
            lang={l}
            title={t('lang.' + l)}
            aria-current={l === locale ? 'true' : undefined}
            onClick={(e) => {
              e.preventDefault()
              setLocale(l)
            }}
          >
            {l === 'en' ? 'EN' : 'PT'}
          </a>
        </span>
      ))}
    </nav>
  )
}

const SCHEME = 'color-scheme'
const meta = () => document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]')!

/** Two states: follow the system, or pin the opposite of what it shows. Flipping back to what
 * the system shows forgets the pin. The pin is set before the first paint (index.html). */
function ThemeToggle() {
  const { t } = useTr()
  useEffect(() => {
    const sync = (e: StorageEvent) => {
      if (e.key === SCHEME) meta().content = e.newValue ?? 'light dark'
    }
    addEventListener('storage', sync)
    return () => removeEventListener('storage', sync)
  }, [])
  const flip = () => {
    const system = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
    const shown = meta().content === 'light dark' ? system : meta().content
    const target = shown === 'dark' ? 'light' : 'dark'
    meta().content = target === system ? 'light dark' : target
    try {
      if (target === system) localStorage.removeItem(SCHEME)
      else localStorage.setItem(SCHEME, target)
    } catch {
      // site data blocked: the theme still applies to this page
    }
  }
  return (
    <button type="button" className="theme-toggle" onClick={flip}>
      <span className="when-light">
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
          <path d="M20.5 14.5A8.5 8.5 0 0 1 9.5 3.5a8.5 8.5 0 1 0 11 11Z" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" />
        </svg>
        <span className="sr-only">{t('theme.to_dark')}</span>
      </span>
      <span className="when-dark">
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
          <circle cx="12" cy="12" r="4.2" fill="none" stroke="currentColor" strokeWidth="1.6" />
          <path
            d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M5.3 18.7l1.6-1.6M17.1 6.9l1.6-1.6"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
          />
        </svg>
        <span className="sr-only">{t('theme.to_light')}</span>
      </span>
    </button>
  )
}
