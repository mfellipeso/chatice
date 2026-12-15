import { useQuery } from '@tanstack/react-query'
import { Link, Outlet, useNavigate } from '@tanstack/react-router'
import { ChevronDown, LogOut, Moon, Settings, Sun, User } from 'lucide-react'
import { useEffect } from 'react'
import { api, queryClient, sessionQuery, toast } from './api'
import { Button } from './components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from './components/ui/dropdown-menu'
import { Toaster } from './components/ui/toast'
import { ToggleGroup, ToggleGroupItem } from './components/ui/toggle-group'
import { adoptLocale, LOCALES, setLocale, useTr, type Locale } from './i18n'
import { initials } from './initials'
import type { User as Account } from './api'

/** The layout: header (brand, navigation, user menu), the page and the footer. Signed out, the
 * language and theme switches sit in the header; signed in, they move into the user menu. */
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
        <nav className="links" aria-label={t('app.title')}>
          {session && <UserNav />}
        </nav>
        <div className="controls">
          {session ? (
            <UserMenu user={session.user} />
          ) : (
            <>
              <Languages />
              <ThemeToggle />
            </>
          )}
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
      <Toaster toaster={toast} side="bottom" align="end" aria-label={t('ui.notifications')} />
    </div>
  )
}

function UserNav() {
  const { t } = useTr()
  return (
    <>
      <Link to="/" activeOptions={{ exact: true }}>
        {t('nav.home')}
      </Link>
      <Link to="/transactions">{t('nav.ledger')}</Link>
      <Link to="/shopping">{t('nav.shopping')}</Link>
      <Link to="/cards">{t('nav.cards')}</Link>
      <Link to="/pots">{t('nav.pots')}</Link>
      <DropdownMenu>
        <DropdownMenuTrigger className="linkish more-btn">
          {t('nav.more')} <ChevronDown />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-44">
          <DropdownMenuItem render={<Link to="/balance" />}>{t('nav.balance')}</DropdownMenuItem>
          <DropdownMenuItem render={<Link to="/fixed" />}>{t('nav.fixed')}</DropdownMenuItem>
          <DropdownMenuItem render={<Link to="/wishes" />}>{t('nav.wishes')}</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </>
  )
}

/** The account, the admin pages and the preferences, behind the user's initials. */
function UserMenu({ user }: { user: Account }) {
  const { t, locale } = useTr()
  const navigate = useNavigate()
  const logout = async () => {
    await api('/logout', { method: 'POST' })
    queryClient.clear()
    await navigate({ to: '/login' })
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger render={<Button type="button" variant="outline" size="icon" className="rounded-full text-xs font-semibold" />}>
        <span aria-hidden="true">{initials(user.display_name)}</span>
        <span className="sr-only">{t('nav.account')}</span>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-52">
        <DropdownMenuGroup>
          <DropdownMenuLabel>{user.display_name}</DropdownMenuLabel>
          <DropdownMenuItem render={<Link to="/profile" />}>
            <User /> {t('nav.profile')}
          </DropdownMenuItem>
          {user.admin && (
            <DropdownMenuItem render={<Link to="/admin" />}>
              <Settings /> {t('nav.admin')}
            </DropdownMenuItem>
          )}
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuRadioGroup value={locale} onValueChange={(l) => l && setLocale(l as Locale)}>
          <DropdownMenuLabel className="text-xs font-normal text-muted-foreground">{t('nav.language')}</DropdownMenuLabel>
          {LOCALES.map((l) => (
            <DropdownMenuRadioItem key={l} value={l} lang={l}>
              {t('lang.' + l)}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={() => flipTheme()}>
          <span className="contents dark:hidden">
            <Moon /> {t('theme.to_dark')}
          </span>
          <span className="hidden dark:contents">
            <Sun /> {t('theme.to_light')}
          </span>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={logout}>
          <LogOut /> {t('nav.logout')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function Languages() {
  const { t, locale } = useTr()
  return (
    <ToggleGroup
      size="sm"
      spacing={0}
      aria-label={t('nav.language')}
      value={[locale]}
      onValueChange={(v) => v[0] && setLocale(v[0] as Locale)}
    >
      {LOCALES.map((l) => (
        <ToggleGroupItem key={l} value={l} lang={l} aria-label={t('lang.' + l)}>
          {l === 'en' ? 'EN' : 'PT'}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  )
}

const SCHEME = 'color-scheme'
const meta = () => document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]')!

/** Two states: follow the system, or pin the opposite of what it shows. Flipping back to what
 * the system shows forgets the pin. The pin is set before the first paint (index.html). */
function flipTheme() {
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

function ThemeToggle() {
  const { t } = useTr()
  useEffect(() => {
    const sync = (e: StorageEvent) => {
      if (e.key === SCHEME) meta().content = e.newValue ?? 'light dark'
    }
    addEventListener('storage', sync)
    return () => removeEventListener('storage', sync)
  }, [])
  return (
    <Button type="button" variant="outline" size="icon" onClick={flipTheme}>
      <span className="dark:hidden">
        <Moon />
        <span className="sr-only">{t('theme.to_dark')}</span>
      </span>
      <span className="hidden dark:inline">
        <Sun />
        <span className="sr-only">{t('theme.to_light')}</span>
      </span>
    </Button>
  )
}
