import { useEffect, useSyncExternalStore } from 'react'
import en from './locales/en.json'
import ptBR from './locales/pt-BR.json'

// Every word the app shows comes from these catalogs. The language is the one picked in the
// header (kept in this browser), else the user's profile locale, else the browser's.

export const LOCALES = ['pt-BR', 'en'] as const
export type Locale = (typeof LOCALES)[number]

const catalogs: Record<Locale, Record<string, string>> = { en, 'pt-BR': ptBR }
const KEY = 'locale'

function stored(): Locale | null {
  try {
    const l = localStorage.getItem(KEY)
    return LOCALES.includes(l as Locale) ? (l as Locale) : null
  } catch {
    return null
  }
}

let current: Locale = stored() ?? (navigator.language.startsWith('en') ? 'en' : 'pt-BR')
// index.html says pt-BR: screen readers and the components read the page's language from it
document.documentElement.lang = current
const listeners = new Set<() => void>()

function apply(l: Locale) {
  current = l
  document.documentElement.lang = l
  listeners.forEach((f) => f())
}

/** The header's language switch: kept in this browser. */
export function setLocale(l: Locale) {
  try {
    localStorage.setItem(KEY, l)
  } catch {
    // site data blocked: the switch still applies to this page
  }
  apply(l)
}

/** The signed-in user's locale, unless this browser picked one. */
export function adoptLocale(l: string) {
  if (!stored() && LOCALES.includes(l as Locale) && l !== current) apply(l as Locale)
}

export function makeTr(locale: Locale) {
  const cat = catalogs[locale]
  const money = new Intl.NumberFormat(locale, { style: 'currency', currency: 'BRL' })
  const plain = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 })
  const t = (key: string) => cat[key] ?? catalogs.en[key] ?? key
  return {
    locale,
    t,
    money: (v: number) => money.format(v),
    /** An amount as typed in a cell: "27,90". */
    decimal: (v: number) => plain.format(v),
    date: (iso?: string | null) =>
      !iso ? '' : locale === 'pt-BR' && /^\d{4}-\d{2}-\d{2}$/.test(iso) ? iso.split('-').reverse().join('/') : iso,
    /** "2026-12" as "December 2026". */
    month: (ym: string) => (/^\d{4}-\d{2}/.test(ym) ? t('month.' + ym.slice(5, 7)) + ' ' + ym.slice(0, 4) : ym),
    /** "2026-12" as "Dec". */
    shortMonth: (ym: string) => t('month.' + ym.slice(5, 7)).slice(0, 3),
    percent: (v: number) => Math.round(v * 100) + '%',
  }
}

export type Tr = ReturnType<typeof makeTr>

// One per locale, shared by every component.
const made = Object.fromEntries(LOCALES.map((l) => [l, makeTr(l)])) as Record<Locale, Tr>

export function useTr(): Tr {
  const l = useSyncExternalStore(
    (f) => (listeners.add(f), () => listeners.delete(f)),
    () => current,
  )
  return made[l]
}

/** This month, YYYY-MM, in local time. */
export function thisMonth(d = new Date()): string {
  return d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0')
}

export function today(d = new Date()): string {
  return thisMonth(d) + '-' + String(d.getDate()).padStart(2, '0')
}

export function addMonths(ym: string, n: number): string {
  const [y, m] = ym.split('-').map(Number)
  return thisMonth(new Date(y, m - 1 + n, 1))
}

/** The page title: "what · chatice". */
export function useTitle(what?: string) {
  const { t } = useTr()
  useEffect(() => {
    document.title = what ? what + ' · ' + t('app.title') : t('app.title')
  }, [what, t])
}
