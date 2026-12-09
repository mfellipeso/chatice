import { useRouter, useSearch } from '@tanstack/react-router'
import { useState } from 'react'
import { api, ApiError, queryClient, sessionQuery } from '../api'
import { useTr } from '../i18n'
import { useTitle } from '../ui'

/** Only a path on this site: never an open redirect. */
const safe = (next?: string) => (next && next.startsWith('/') && !next.startsWith('//') ? next : '/')

export function Login() {
  const { t } = useTr()
  useTitle(t('login.title'))
  const { next } = useSearch({ from: '/login' })
  const router = useRouter()
  const [error, setError] = useState('')
  const submit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const f = new FormData(e.currentTarget)
    try {
      const s = await api('/login', { method: 'POST', body: { username: f.get('username'), password: f.get('password') } })
      queryClient.setQueryData(sessionQuery.queryKey, s)
      router.history.push(safe(next))
    } catch (err) {
      setError(err instanceof ApiError && err.status === 401 ? t('login.error') : (err as Error).message)
    }
  }
  return (
    <section className="hero split">
      <div>
        <p className="eyebrow">{t('app.tagline')}</p>
        <h1 className="display">{t('login.headline')}</h1>
      </div>
      <div className="pane">
        <h2 className="pane-title">{t('login.title')}</h2>
        {error && (
          <p className="error" role="alert">
            ✗ {error}
          </p>
        )}
        <form className="stack" onSubmit={submit}>
          <label htmlFor="username">{t('login.username')}</label>
          <input id="username" name="username" type="text" autoComplete="username" autoCapitalize="none" spellCheck={false} required />
          <label htmlFor="password">{t('login.password')}</label>
          <input id="password" name="password" type="password" autoComplete="current-password" required />
          <button type="submit" className="primary">
            ❯ {t('login.submit')}
          </button>
        </form>
      </div>
    </section>
  )
}
