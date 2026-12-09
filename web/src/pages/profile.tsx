import { useSuspenseQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { api, ApiError, write, type User } from '../api'
import { LOCALES, setLocale, useTr, type Locale } from '../i18n'
import { Crumbs, useTitle } from '../ui'

type Contact = { channel: string; phone: string; verified: boolean; pending: boolean }
type Profile = { user: User; contacts: Contact[]; channels: { name: string; on: boolean }[] }

export const PRONOUNS = ['he', 'she', 'they', 'any']

type Note = { ok?: string; error?: string }

function Notice({ note }: { note: Note }) {
  if (note.ok)
    return (
      <p className="ok" role="status">
        ✓ {note.ok}
      </p>
    )
  if (note.error)
    return (
      <p className="error" role="alert">
        ✗ {note.error}
      </p>
    )
  return null
}

export function LocaleSelect({ label, value }: { label: string; value: string }) {
  const { t } = useTr()
  return (
    <>
      <label htmlFor="locale">{label}</label>
      <select id="locale" name="locale" defaultValue={value || 'pt-BR'}>
        {LOCALES.map((l) => (
          <option key={l} value={l}>
            {t('lang.' + l)}
          </option>
        ))}
      </select>
    </>
  )
}

export function PronounSelect({ value }: { value: string }) {
  const { t } = useTr()
  return (
    <>
      <label htmlFor="pronouns">{t('ui.pronouns')}</label>
      <select id="pronouns" name="pronouns" defaultValue={value}>
        <option value="">{t('pronouns.none')}</option>
        {PRONOUNS.map((p) => (
          <option key={p} value={p}>
            {t('pronouns.' + p)}
          </option>
        ))}
      </select>
    </>
  )
}

/** New password and its confirmation. */
export function NewPassword({ name, label }: { name: string; label: string }) {
  const { t } = useTr()
  return (
    <>
      <label htmlFor={name}>{label}</label>
      <input id={name} name={name} type="password" autoComplete="new-password" minLength={8} required />
      <label htmlFor="confirm">{t('ui.repeat_password')}</label>
      <input id="confirm" name="confirm" type="password" autoComplete="new-password" minLength={8} required />
    </>
  )
}

const CODE_STATUS: Record<string, (channel: string) => string> = {
  code_sent: () => 'profile.code_sent',
  code_wait: () => 'profile.code_wait',
  share_phone: (channel) => 'profile.' + channel + '_share',
  channel_off: () => 'profile.channel_off',
}

/** The user's own profile: name, chat phones (confirmed with a code from the bot), language,
 * pronouns and password. */
export function Profile() {
  const { t } = useTr()
  useTitle(t('profile.title'))
  const p = useSuspenseQuery({ queryKey: ['profile'], queryFn: () => api<Profile>('/profile') }).data
  const [note, setNote] = useState<Note>({})
  const [pwNote, setPwNote] = useState<Note>({})
  const contact = (channel: string) => p.contacts.find((c) => c.channel === channel)
  const fail = (e: unknown) => setNote({ error: (e as Error).message })

  const save = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const f = new FormData(e.currentTarget)
    try {
      await write('PUT', '/profile', { display_name: f.get('display_name'), locale: f.get('locale'), pronouns: f.get('pronouns') })
      for (const c of p.channels) {
        const phone = String(f.get(c.name) ?? '')
        if (phone.replace(/\D/g, '') !== (contact(c.name)?.phone ?? '')) await write('PUT', '/profile/phones/' + c.name, { phone })
      }
      setLocale(f.get('locale') as Locale)
      setNote({ ok: t('profile.saved') })
    } catch (err) {
      fail(err)
    }
  }

  // Saves the typed phone and asks the channel's bot to send it a code.
  const verify = async (channel: string, form: HTMLFormElement) => {
    try {
      await write('PUT', '/profile/phones/' + channel, { phone: new FormData(form).get(channel) })
      const { status } = await write<{ status: string }>('POST', '/profile/phones/' + channel + '/code')
      const key = CODE_STATUS[status]?.(channel) ?? status
      setNote(status === 'code_sent' ? { ok: t(key) } : { error: t(key) })
    } catch (err) {
      fail(err)
    }
  }

  const confirm = (channel: string) => async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    try {
      await write('POST', '/profile/phones/' + channel + '/confirm', { code: new FormData(e.currentTarget).get('code') })
      setNote({ ok: t('profile.confirmed') })
    } catch (err) {
      setNote({ error: err instanceof ApiError && err.status === 422 ? t('profile.bad_code') : (err as Error).message })
    }
  }

  const changePassword = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const f = new FormData(form)
    if (f.get('new') !== f.get('confirm')) return setPwNote({ error: t('profile.password_mismatch') })
    try {
      await api('/profile/password', { method: 'PUT', body: { current: f.get('current'), new: f.get('new') } })
      form.reset()
      setPwNote({ ok: t('profile.password_saved') })
    } catch (err) {
      const status = err instanceof ApiError ? err.status : 0
      setPwNote({ error: status === 403 ? t('profile.password_wrong') : status === 422 ? t('profile.password_short') : (err as Error).message })
    }
  }

  return (
    <>
      <section className="hero">
        <Crumbs current={t('profile.title') + ' · ' + p.user.username} />
        <h1 className="display">{t('profile.headline')}</h1>
      </section>
      <section className="block">
        <div className="panes">
          <section className="pane">
            <h2 className="pane-title">{t('profile.title')}</h2>
            <Notice note={note} />
            <form className="stack" onSubmit={save}>
              <label htmlFor="display_name">{t('profile.display_name')}</label>
              <input id="display_name" name="display_name" type="text" autoComplete="nickname" defaultValue={p.user.display_name} required />
              {p.channels.map((c) => {
                const k = contact(c.name)
                return (
                  <div key={c.name} style={{ display: 'contents' }}>
                    <label htmlFor={c.name}>
                      {t('profile.' + c.name)}
                      {k && ' · '}
                      {k && <span className="dim">{k.verified ? '✓ ' + t('profile.verified') : t('profile.unconfirmed')}</span>}
                    </label>
                    <div className="field-row">
                      <input id={c.name} name={c.name} type="tel" inputMode="tel" autoComplete="off" defaultValue={k?.phone ?? ''} />
                      {!k?.verified && (
                        <button type="button" onClick={(e) => verify(c.name, e.currentTarget.form!)}>
                          {t('profile.verify')}
                        </button>
                      )}
                    </div>
                    {k?.pending && (
                      <>
                        <label htmlFor={'code-' + c.name}>{t('profile.code_' + c.name)}</label>
                        <div className="field-row">
                          <input
                            id={'code-' + c.name}
                            name="code"
                            form={'confirm-' + c.name}
                            className="otp"
                            type="text"
                            inputMode="numeric"
                            autoComplete="one-time-code"
                            pattern="[0-9]{6}"
                            required
                            onInput={(e) => /^\d{6}$/.test(e.currentTarget.value) && e.currentTarget.form?.requestSubmit()}
                          />
                          <button type="submit" form={'confirm-' + c.name}>
                            {t('profile.confirm')}
                          </button>
                        </div>
                      </>
                    )}
                  </div>
                )
              })}
              <LocaleSelect label={t('profile.locale')} value={p.user.locale} />
              <PronounSelect value={p.user.pronouns ?? ''} />
              <button type="submit" className="primary">
                ❯ {t('profile.save')}
              </button>
            </form>
            {p.channels.map((c) => (
              <form key={c.name} id={'confirm-' + c.name} hidden onSubmit={confirm(c.name)} />
            ))}
          </section>
          <section className="pane">
            <h2 className="pane-title">{t('profile.password_title')}</h2>
            <Notice note={pwNote} />
            <form className="stack" onSubmit={changePassword}>
              <input type="text" name="username" autoComplete="username" defaultValue={p.user.username} hidden />
              <label htmlFor="current">{t('profile.current_password')}</label>
              <input id="current" name="current" type="password" autoComplete="current-password" required />
              <NewPassword name="new" label={t('profile.new_password')} />
              <button type="submit" className="primary">
                ❯ {t('profile.change_password')}
              </button>
            </form>
          </section>
        </div>
      </section>
    </>
  )
}
