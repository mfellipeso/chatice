import { useSuspenseQuery } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { useRef, useState } from 'react'
import { act, api, ApiError, queryClient, sessionQuery, setupQuery, write, type User } from '../api'
import { useTr } from '../i18n'
import { Check, Delete, Toolbar, useTitle } from '../ui'
import { LocaleSelect, NewPassword, PronounSelect } from './profile'

type Member = User & { contacts: { channel: string; phone: string; verified: boolean }[] }
type Provider = { id: string; name: string; model: string }
type Settings = {
  providers: Provider[]
  ais: { id: number; provider: string; model: string; key_set: boolean; key_hint: string; active: boolean }[]
  telegram: { token_set: boolean; token_hint: string; bot: string; enabled: boolean; on: boolean }
}

const settingsQuery = { queryKey: ['admin-settings'], queryFn: () => api<Settings>('/admin/settings') }

/** First visit to a fresh app: whoever opens it makes the admin account. */
export function Setup() {
  const { t } = useTr()
  useTitle(t('setup.title'))
  const navigate = useNavigate()
  const [error, setError] = useState('')
  const submit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const f = Object.fromEntries(new FormData(e.currentTarget))
    if (f.password !== f.confirm) return setError(t('admin.password_mismatch'))
    try {
      const s = await api<{ user: User }>('/setup', { method: 'POST', body: f })
      queryClient.setQueryData(setupQuery.queryKey, { needed: false })
      queryClient.setQueryData(sessionQuery.queryKey, s)
      await navigate({ to: '/admin' })
    } catch (err) {
      setError(err instanceof ApiError && err.status === 409 ? t('setup.done') : (err as Error).message)
    }
  }
  return (
    <section className="hero split">
      <div>
        <p className="eyebrow">{t('setup.eyebrow')}</p>
        <h1 className="display">{t('setup.headline')}</h1>
        <p className="dim">{t('setup.intro')}</p>
      </div>
      <div className="pane">
        <h2 className="pane-title">{t('setup.title')}</h2>
        {error && (
          <p className="error" role="alert">
            ✗ {error}
          </p>
        )}
        <form className="stack" onSubmit={submit}>
          <label htmlFor="username">{t('admin.username')}</label>
          <input id="username" name="username" type="text" autoComplete="username" autoCapitalize="none" spellCheck={false} pattern="[a-z0-9._\-]+" required autoFocus />
          <label htmlFor="display_name">{t('admin.display_name')}</label>
          <input id="display_name" name="display_name" type="text" autoComplete="name" required />
          <LocaleSelect label={t('admin.locale')} value="pt-BR" />
          <PronounSelect value="" />
          <NewPassword name="password" label={t('login.password')} />
          <button type="submit" className="primary">
            ❯ {t('setup.submit')}
          </button>
        </form>
      </div>
    </section>
  )
}

/** The admin area: household members, the AI and the Telegram bot. */
export function Admin() {
  const { t } = useTr()
  useTitle(t('admin.title'))
  const users = useSuspenseQuery({ queryKey: ['admin-users'], queryFn: () => api<Member[]>('/admin/users') }).data
  const me = useSuspenseQuery(sessionQuery).data?.user
  return (
    <>
      <section className="hero">
        <p className="eyebrow">{t('admin.title')}</p>
        <h1 className="display">{t('admin.headline')}</h1>
      </section>
      <section className="block">
        <div className="panes">
          <AIPane />
          <section className="pane wide" aria-labelledby="users-title">
            <h2 className="pane-title" id="users-title">
              {t('admin.users')} <span className="dim">{users.length}</span>
            </h2>
            <Toolbar onNew={() => document.querySelector<HTMLDialogElement>('#user-dialog')!.showModal()} />
            <UserDialog />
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
                          {u.username} {u.admin && <span className="dim">· {t('admin.is_admin')}</span>}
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
                        <td>{u.id !== me?.id && <Delete label={t('ui.delete') + ': ' + u.username} onDelete={() => act(write('DELETE', '/admin/users/' + u.id))} />}</td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            </div>
          </section>
          <TelegramPane />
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

/** Registers a household member: same sheet as the AI's. */
function UserDialog() {
  const { t } = useTr()
  const dialog = useRef<HTMLDialogElement>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const create = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const f = Object.fromEntries(new FormData(form))
    if (f.password !== f.confirm) return setError(t('admin.password_mismatch'))
    setBusy(true)
    try {
      await write('POST', '/admin/users', f)
      form.reset()
      setError('')
      dialog.current?.close()
    } catch (err) {
      setError(err instanceof ApiError && err.status === 409 ? t('admin.username_taken') : (err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <dialog ref={dialog} id="user-dialog" className="sheet" aria-labelledby="user-dialog-title" {...({ closedby: 'any' } as object)}>
      <header className="sheet-head">
        <h1 id="user-dialog-title">{t('admin.new_user')}</h1>
        <button type="button" className="linkish close" aria-label={t('ui.close')} {...({ command: 'close', commandfor: 'user-dialog' } as object)}>
          ✕
        </button>
      </header>
      <p className="dim">{t('admin.new_user_intro')}</p>
      <form className="stack" onSubmit={create}>
        <label htmlFor="username">{t('admin.username')}</label>
        <input
          ref={(el) => el?.setAttribute('autofocus', '')}
          id="username"
          name="username"
          type="text"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          pattern="[a-z0-9._\-]+"
          required
        />
        <p className="hint dim">{t('admin.username_hint')}</p>
        <label htmlFor="display_name">{t('admin.display_name')}</label>
        <input id="display_name" name="display_name" type="text" autoComplete="off" required />
        <label htmlFor="telegram">{t('profile.telegram')}</label>
        <input id="telegram" name="telegram" type="tel" inputMode="tel" autoComplete="off" placeholder="5511987654321" />
        <p className="hint dim">{t('admin.telegram_hint')}</p>
        <LocaleSelect label={t('admin.locale')} value="pt-BR" />
        <PronounSelect value="" />
        <NewPassword name="password" label={t('admin.initial_password')} />
        <p className="hint dim">{t('admin.password_hint')}</p>
        {error && (
          <p className="error" role="alert">
            ✗ {error}
          </p>
        )}
        <button type="submit" className="primary" disabled={busy}>
          ❯ {t('admin.create')}
        </button>
      </form>
    </dialog>
  )
}

/** A saved secret as a filled field shows it: dots and its last characters. */
const masked = (hint: string) => '•'.repeat(12) + hint

const icon = (id: string) => '/providers/' + id + '.svg'

/** The AIs the admin added: one marked is the one the assistant answers with. */
function AIPane() {
  const { t } = useTr()
  const s = useSuspenseQuery(settingsQuery).data
  const [error, setError] = useState('')
  const open = () => document.querySelector<HTMLDialogElement>('#ai-dialog')!.showModal()
  const change = async (method: string, path: string, body?: unknown) => {
    try {
      queryClient.setQueryData(settingsQuery.queryKey, await api<Settings>(path, { method, body }))
      setError('')
    } catch (err) {
      setError(err instanceof ApiError && err.status === 422 ? t('ai.check_failed') + ' (' + err.message + ')' : (err as Error).message)
    }
  }
  const name = (id: string) => s.providers.find((p) => p.id === id)?.name ?? id
  return (
    <section className="pane wide" aria-labelledby="ai-title">
      <h2 className="pane-title" id="ai-title">
        {t('ai.title')} <span className="dim">{s.ais.length}</span>
      </h2>
      <Toolbar onNew={open} />
      {error && (
        <p className="error" role="alert">
          ✗ {error}
        </p>
      )}
      {s.ais.length === 0 ? (
        <p className="warn empty">{t('ai.none')}</p>
      ) : (
        <div className="table-wrap">
          <table className="rows">
            <thead>
              <tr>
                <th scope="col" className="check-cell">
                  <span className="sr-only">{t('ai.in_use')}</span>
                </th>
                <th scope="col">{t('ai.provider')}</th>
                <th scope="col">{t('ai.model')}</th>
                <th scope="col">{t('ai.key')}</th>
                <th scope="col">
                  <span className="sr-only">{t('ui.actions')}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {s.ais.map((a) => (
                <tr key={a.id}>
                  <td className="check-cell">
                    <Check
                      checked={a.active}
                      label={t('ai.in_use') + ': ' + name(a.provider) + ' ' + a.model}
                      onToggle={() => (a.active ? Promise.resolve() : change('PUT', '/admin/ais/active', { id: a.id }))}
                    />
                  </td>
                  <th scope="row">
                    <span className="provider-name">
                      <img className="provider-icon" src={icon(a.provider)} width="20" height="20" alt="" />
                      {name(a.provider)}
                    </span>
                  </th>
                  <td>
                    <code>{a.model}</code>
                  </td>
                  <td className="dim">{a.key_set ? masked(a.key_hint) : '—'}</td>
                  <td>{!a.active && <Delete label={t('ui.delete') + ': ' + a.model} onDelete={() => change('DELETE', '/admin/ais/' + a.id)} />}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <AIDialog settings={s} />
    </section>
  )
}

function AIDialog({ settings }: { settings: Settings }) {
  const { t } = useTr()
  const dialog = useRef<HTMLDialogElement>(null)
  const [provider, setProvider] = useState(settings.providers[0].id)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const chosen = settings.providers.find((p) => p.id === provider)!
  const submit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const f = Object.fromEntries(new FormData(form))
    setBusy(true)
    try {
      queryClient.setQueryData(settingsQuery.queryKey, await api<Settings>('/admin/ais', { method: 'POST', body: f }))
      setError('')
      form.reset()
      dialog.current?.close()
    } catch (err) {
      setError(err instanceof ApiError && err.status === 422 ? t('ai.check_failed') + ' (' + err.message + ')' : (err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <dialog ref={dialog} id="ai-dialog" className="sheet" aria-labelledby="ai-dialog-title" {...({ closedby: 'any' } as object)}>
      <header className="sheet-head">
        <h1 id="ai-dialog-title">{t('ai.add')}</h1>
        <button type="button" className="linkish close" aria-label={t('ui.close')} {...({ command: 'close', commandfor: 'ai-dialog' } as object)}>
          ✕
        </button>
      </header>
      <p className="dim">{t('ai.intro')}</p>
      <form className="stack" onSubmit={submit}>
        <label htmlFor="ai-provider">{t('ai.provider')}</label>
        {/* the native autofocus attribute: the dialog focuses it on showModal (React's autoFocus only runs on mount) */}
        <select ref={(el) => el?.setAttribute('autofocus', '')} id="ai-provider" name="provider" className="rich-select" value={provider} onChange={(e) => setProvider(e.target.value)}>
          <button type="button">
            {/* @ts-expect-error: customizable select, not in React's types yet */}
            <selectedcontent />
          </button>
          {settings.providers.map((p) => (
            <option key={p.id} value={p.id}>
              <img className="provider-icon" src={icon(p.id)} width="20" height="20" alt="" />
              <span>{p.name}</span>
            </option>
          ))}
        </select>
        <label htmlFor="ai-model">{t('ai.model')}</label>
        <input key={provider} id="ai-model" name="model" type="text" autoComplete="off" spellCheck={false} defaultValue={chosen.model} placeholder={chosen.model} />
        <p className="hint dim">{t('ai.model_hint')}</p>
        <label htmlFor="ai-key">{t('ai.key')}</label>
        <Secret id="ai-key" name="api_key" placeholder={t('ai.key_paste')} required />
        <p className="hint dim">{t('ai.key_hint')}</p>
        {error && (
          <p className="error" role="alert">
            ✗ {error}
          </p>
        )}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? t('ai.checking') : '❯ ' + t('ai.save')}
        </button>
      </form>
    </dialog>
  )
}

/** A key or token field: hidden by default, with a button to show what was pasted. */
function Secret({ id, name, placeholder, required }: { id: string; name: string; placeholder: string; required?: boolean }) {
  const { t } = useTr()
  const [shown, setShown] = useState(false)
  return (
    <div className="secret">
      <input id={id} name={name} type={shown ? 'text' : 'password'} autoComplete="off" spellCheck={false} placeholder={placeholder} required={required} />
      <button type="button" className="linkish" aria-pressed={shown} aria-label={t('ui.show_secret')} onClick={() => setShown(!shown)}>
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
          <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z" />
          <circle cx="12" cy="12" r="3" />
          {!shown && <path d="M4 20 20 4" />}
        </svg>
      </button>
    </div>
  )
}

/** The Telegram bot: a switch to run it, and its token, checked with Telegram before it is kept. */
function TelegramPane() {
  const { t } = useTr()
  const s = useSuspenseQuery(settingsQuery).data.telegram
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const send = async (path: string, body: unknown, form?: HTMLFormElement) => {
    setBusy(true)
    try {
      queryClient.setQueryData(settingsQuery.queryKey, await api<Settings>(path, { method: 'PUT', body }))
      setError('')
      form?.reset()
    } catch (err) {
      setError(err instanceof ApiError && err.status === 422 ? t('bot.refused') + ' (' + err.message + ')' : (err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="pane" aria-labelledby="telegram-title">
      <h2 className="pane-title" id="telegram-title">
        {t('profile.telegram')}
      </h2>
      <label className="switch-row">
        <input
          type="checkbox"
          role="switch"
          {...({ switch: '' } as object)}
          checked={s.enabled}
          disabled={!s.token_set || busy}
          onChange={(e) => send('/admin/telegram/enabled', { enabled: e.currentTarget.checked })}
        />
        <span>
          {s.enabled ? t('bot.on') : t('bot.off')}
          {s.bot && <span className="dim"> · @{s.bot}</span>}
        </span>
      </label>
      {error && (
        <p className="error" role="alert">
          ✗ {error}
        </p>
      )}
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          send('/admin/telegram', { token: new FormData(e.currentTarget).get('token') }, e.currentTarget)
        }}
      >
        <label htmlFor="telegram-token">{t('bot.token')}</label>
        <Secret id="telegram-token" name="token" placeholder={s.token_set ? masked(s.token_hint) : '123456:ABC…'} required />
        <p className="hint dim">{t('bot.token_hint')}</p>
        <button type="submit" className="primary" disabled={busy}>
          ❯ {t('ai.save')}
        </button>
      </form>
    </section>
  )
}
