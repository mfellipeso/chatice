import { useQuery } from '@tanstack/react-query'
import { Link, Outlet, useNavigate } from '@tanstack/react-router'
import { ChevronDown, Moon, Sun } from 'lucide-react'
import { useEffect } from 'react'
import { api, queryClient, sessionQuery } from './api'
import { Button } from './components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from './components/ui/dropdown-menu'
import { Toaster } from './components/ui/sonner'
import { adoptLocale, LOCALES, setLocale, useTr } from './i18n'

/** The layout: header (brand, navigation, language, theme), the page and the footer. */
export function Shell() {
  const { t } = useTr()
  const session = useQuery(sessionQuery).data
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
          {session && <UserNav admin={session.user.admin} />}
        </nav>
        <div className="controls">
          <Languages />
          <ThemeToggle />
        </div>
      </header>
      <main>
        <Outlet />
      </main>
      <footer className="foot">
        <span>
          {t('app.title')} · {t('app.tagline')}
        </span>
        <span>v0.1</span>
      </footer>
      <Toaster position="bottom-right" duration={6000} />
    </div>
  )
}

function UserNav({ admin }: { admin: boolean }) {
  const { t } = useTr()
  const navigate = useNavigate()
  const logout = async () => {
    await api('/logout', { method: 'POST' })
    queryClient.clear()
    await navigate({ to: '/login' })
  }
  return (
    <>
      <Link to="/" activeOptions={{ exact: true }}>
        {t('nav.home')}
      </Link>
      <Link to="/transactions">{t('nav.ledger')}</Link>
      <Link to="/shopping">{t('nav.shopping')}</Link>
      <Link to="/cards">{t('nav.cards')}</Link>
      <Link to="/pots">{t('nav.pots')}</Link>
      {admin && <Link to="/admin">{t('nav.admin')}</Link>}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button type="button" className="linkish more-btn">
            {t('nav.more')} <ChevronDown />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-44">
          <DropdownMenuItem asChild>
            <Link to="/balance">{t('nav.balance')}</Link>
          </DropdownMenuItem>
          <DropdownMenuItem asChild>
            <Link to="/fixed">{t('nav.fixed')}</Link>
          </DropdownMenuItem>
          <DropdownMenuItem asChild>
            <Link to="/wishes">{t('nav.wishes')}</Link>
          </DropdownMenuItem>
          <DropdownMenuItem asChild>
            <Link to="/profile">{t('nav.profile')}</Link>
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={logout}>{t('nav.logout')}</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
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
    <Button type="button" variant="outline" size="icon" className="theme-toggle" onClick={flip}>
      <span className="when-light">
        <Moon />
        <span className="sr-only">{t('theme.to_dark')}</span>
      </span>
      <span className="when-dark">
        <Sun />
        <span className="sr-only">{t('theme.to_light')}</span>
      </span>
    </Button>
  )
}
