import { useSuspenseQuery } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { useState } from 'react'
import { act, api, ApiError, queryClient, sessionQuery, write, type User } from '../api'
import { useTr } from '../i18n'
import { Delete, useTitle } from '../ui'
import { LocaleSelect, NewPassword, PronounSelect } from './profile'

type Member = User & { contacts: { channel: string; phone: string; verified: boolean }[] }

export function AdminLogin() {
  const { t } = useTr()
  useTitle(t('admin.login_title'))
  const navigate = useNavigate()
  const [error, setError] = useState('')
  const submit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    try {
      await api('/admin/login', { method: 'POST', body: { password: new FormData(e.currentTarget).get('password') } })
      queryClient.setQueryData(sessionQuery.queryKey, { admin: true })
      await navigate({ to: '/admin' })
    } catch (err) {
      const status = err instanceof ApiError ? err.status : 0
      setError(status === 401 ? t('admin.login_error') : status === 503 ? t('admin.disabled') : (err as Error).message)
    }
  }
  return (
    <section className="hero split">
      <div>
        <p className="eyebrow">{t('admin.title')}</p>
        <h1 className="display">{t('admin.headline')}</h1>
      </div>
      <div className="pane">
        <h2 className="pane-title">{t('admin.login_title')}</h2>
        {error && (
          <p className="error" role="alert">
            ✗ {error}
          </p>
        )}
        <form className="stack" onSubmit={submit}>
          <input type="text" name="username" autoComplete="username" defaultValue="admin" hidden />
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

/** The admin area: register and remove household members. */
export function Admin() {
  const { t } = useTr()
  useTitle(t('admin.title'))
  const users = useSuspenseQuery({ queryKey: ['admin-users'], queryFn: () => api<Member[]>('/admin/users') }).data
  const [error, setError] = useState('')
  const create = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const f = Object.fromEntries(new FormData(form))
    if (f.password !== f.confirm) return setError(t('admin.password_mismatch'))
    try {
      await write('POST', '/admin/users', f)
      form.reset()
      setError('')
    } catch (err) {
      setError(err instanceof ApiError && err.status === 409 ? t('admin.username_taken') : (err as Error).message)
    }
  }
  return (
    <>
      <section className="hero">
        <p className="eyebrow">{t('admin.title')}</p>
        <h1 className="display">{t('admin.headline')}</h1>
      </section>
      <section className="block">
        <div className="panes">
          <section className="pane wide" aria-labelledby="users-title">
            <h2 className="pane-title" id="users-title">
              {t('admin.users')} <span className="dim">{users.length}</span>
            </h2>
            {users.length === 0 ? (
              <p className="dim empty">└ {t('admin.no_users')}</p>
            ) : (
              <div className="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th scope="col">{t('admin.username')}</th>
                      <th scope="col">{t('admin.display_name')}</th>
                      <th scope="col">{t('profile.telegram')}</th>
                      <th scope="col">{t('admin.locale')}</th>
                      <th scope="col">
                        <span className="sr-only">{t('ui.actions')}</span>
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {users.map((u) => {
                      const k = u.contacts.find((c) => c.channel === 'telegram')
                      return (
                        <tr key={u.id}>
                          <th scope="row">
                            <span className="dot ok" aria-hidden="true">
                              ●
                            </span>{' '}
                            {u.username}
                          </th>
                          <td>{u.display_name}</td>
                          <td>
                            {k ? (
                              <>
                                +{k.phone} <span className="dim">{k.verified ? '✓ ' + t('profile.verified') : t('profile.unconfirmed')}</span>
                              </>
                            ) : (
                              <span className="dim">—</span>
                            )}
                          </td>
                          <td>{u.locale}</td>
                          <td>
                            <Delete label={t('ui.delete') + ': ' + u.username} confirm={t('admin.confirm_delete')} onDelete={() => act(write('DELETE', '/admin/users/' + u.id))} />
                          </td>
                        </tr>
                      )
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </section>
          <section className="pane">
            <h2 className="pane-title">+ {t('admin.new_user')}</h2>
            {error && (
              <p className="error" role="alert">
                ✗ {error}
              </p>
            )}
            <form className="stack" onSubmit={create}>
              <label htmlFor="username">{t('admin.username')}</label>
              <input id="username" name="username" type="text" autoComplete="off" autoCapitalize="none" spellCheck={false} pattern="[a-z0-9._\-]+" required />
              <label htmlFor="display_name">{t('admin.display_name')}</label>
              <input id="display_name" name="display_name" type="text" autoComplete="off" required />
              <label htmlFor="telegram">{t('profile.telegram')}</label>
              <input id="telegram" name="telegram" type="tel" inputMode="tel" autoComplete="off" placeholder="5511987654321" />
              <LocaleSelect label={t('admin.locale')} value="pt-BR" />
              <PronounSelect value="" />
              <NewPassword name="password" label={t('admin.initial_password')} />
              <button type="submit" className="primary">
                ❯ {t('admin.create')}
              </button>
            </form>
          </section>
          <section className="pane">
            <h2 className="pane-title">{t('admin.bot_photo')}</h2>
            <p className="dim">{t('admin.bot_photo_hint')}</p>
            <div className="bot-photos">
              {(['bot-light', 'bot-dark', 'bot-green'] as const).map((name) => (
                <a key={name} href={'/' + name + '.png'} download={'chatice-' + name + '.png'}>
                  <img src={'/' + name + '.png'} width="96" height="96" alt="" loading="lazy" />
                  {t('admin.' + name.replace('-', '_'))}
                </a>
              ))}
            </div>
          </section>
        </div>
      </section>
    </>
  )
}
