import { useSuspenseQuery } from '@tanstack/react-query'
import { REGEXP_ONLY_DIGITS } from 'input-otp'
import { useState } from 'react'
import { toast } from 'sonner'
import { api, ApiError, write, type User } from '../api'
import { Button } from '../components/ui/button'
import { Input } from '../components/ui/input'
import { InputOTP, InputOTPGroup, InputOTPSlot } from '../components/ui/input-otp'
import { Label } from '../components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '../components/ui/select'
import { LOCALES, setLocale, useTr, type Locale } from '../i18n'
import { Crumbs, useTitle } from '../ui'

type Contact = { channel: string; phone: string; verified: boolean; pending: boolean }
type Profile = { user: User; contacts: Contact[]; channels: { name: string; on: boolean }[] }

export const PRONOUNS = ['he', 'she', 'they', 'any']

export function LocaleSelect({ label, value }: { label: string; value: string }) {
  const { t } = useTr()
  return (
    <>
      <Label htmlFor="locale">{label}</Label>
      <Select name="locale" defaultValue={value || 'pt-BR'}>
        <SelectTrigger id="locale" className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {LOCALES.map((l) => (
            <SelectItem key={l} value={l}>
              {t('lang.' + l)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </>
  )
}

// "No pronouns" is sent blank, but a select item needs a value.
const NONE = '*'

export function PronounSelect({ value }: { value: string }) {
  const { t } = useTr()
  const [picked, setPicked] = useState(value || NONE)
  return (
    <>
      <Label htmlFor="pronouns">{t('ui.pronouns')}</Label>
      <Select value={picked} onValueChange={setPicked}>
        <SelectTrigger id="pronouns" className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={NONE}>{t('pronouns.none')}</SelectItem>
          {PRONOUNS.map((p) => (
            <SelectItem key={p} value={p}>
              {t('pronouns.' + p)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <input type="hidden" name="pronouns" value={picked === NONE ? '' : picked} />
    </>
  )
}

/** New password and its confirmation. */
export function NewPassword({ name, label }: { name: string; label: string }) {
  const { t } = useTr()
  return (
    <>
      <Label htmlFor={name}>{label}</Label>
      <Input id={name} name={name} type="password" autoComplete="new-password" minLength={8} required />
      <Label htmlFor="confirm">{t('ui.repeat_password')}</Label>
      <Input id="confirm" name="confirm" type="password" autoComplete="new-password" minLength={8} required />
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
  const contact = (channel: string) => p.contacts.find((c) => c.channel === channel)
  const fail = (e: unknown) => toast.error((e as Error).message)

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
      toast.success(t('profile.saved'))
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
      if (status === 'code_sent') toast.success(t(key))
      else toast.error(t(key))
    } catch (err) {
      fail(err)
    }
  }

  const confirm = (channel: string) => async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    try {
      await write('POST', '/profile/phones/' + channel + '/confirm', { code: new FormData(e.currentTarget).get('code') })
      toast.success(t('profile.confirmed'))
    } catch (err) {
      toast.error(err instanceof ApiError && err.status === 422 ? t('profile.bad_code') : (err as Error).message)
    }
  }

  const changePassword = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const f = new FormData(form)
    if (f.get('new') !== f.get('confirm')) return toast.error(t('profile.password_mismatch'))
    try {
      await api('/profile/password', { method: 'PUT', body: { current: f.get('current'), new: f.get('new') } })
      form.reset()
      toast.success(t('profile.password_saved'))
    } catch (err) {
      const status = err instanceof ApiError ? err.status : 0
      toast.error(status === 403 ? t('profile.password_wrong') : status === 422 ? t('profile.password_short') : (err as Error).message)
    }
  }

  return (
    <>
      <section className="hero">
        <Crumbs current={t('profile.title') + ' · ' + p.user.username} />
        <h1 className="display">{t('profile.headline')}</h1>
      </section>
      <section className="page-block">
        <div className="panes">
          <section className="pane">
            <h2 className="pane-title">{t('profile.title')}</h2>
            <form className="stack" onSubmit={save}>
              <Label htmlFor="display_name">{t('profile.display_name')}</Label>
              <Input id="display_name" name="display_name" type="text" autoComplete="nickname" defaultValue={p.user.display_name} required />
              {p.channels.map((c) => {
                const k = contact(c.name)
                return (
                  <div key={c.name} style={{ display: 'contents' }}>
                    <Label htmlFor={c.name}>
                      {t('profile.' + c.name)}
                      {k && <span className="dim">· {k.verified ? '✓ ' + t('profile.verified') : t('profile.unconfirmed')}</span>}
                    </Label>
                    <div className="field-row">
                      <Input id={c.name} name={c.name} type="tel" inputMode="tel" autoComplete="off" defaultValue={k?.phone ?? ''} />
                      {!k?.verified && (
                        <Button type="button" variant="outline" onClick={(e) => verify(c.name, e.currentTarget.form!)}>
                          {t('profile.verify')}
                        </Button>
                      )}
                    </div>
                    {k?.pending && (
                      <>
                        <Label htmlFor={'code-' + c.name}>{t('profile.code_' + c.name)}</Label>
                        <div className="field-row">
                          <InputOTP
                            id={'code-' + c.name}
                            name="code"
                            form={'confirm-' + c.name}
                            maxLength={6}
                            pattern={REGEXP_ONLY_DIGITS}
                            required
                            onComplete={() => document.querySelector<HTMLFormElement>('#confirm-' + c.name)?.requestSubmit()}
                          >
                            <InputOTPGroup>
                              {[0, 1, 2, 3, 4, 5].map((i) => (
                                <InputOTPSlot key={i} index={i} />
                              ))}
                            </InputOTPGroup>
                          </InputOTP>
                          <Button type="submit" variant="outline" form={'confirm-' + c.name}>
                            {t('profile.confirm')}
                          </Button>
                        </div>
                      </>
                    )}
                  </div>
                )
              })}
              <LocaleSelect label={t('profile.locale')} value={p.user.locale} />
              <PronounSelect value={p.user.pronouns ?? ''} />
              <Button type="submit">❯ {t('profile.save')}</Button>
            </form>
            {p.channels.map((c) => (
              <form key={c.name} id={'confirm-' + c.name} hidden onSubmit={confirm(c.name)} />
            ))}
          </section>
          <section className="pane">
            <h2 className="pane-title">{t('profile.password_title')}</h2>
            <form className="stack" onSubmit={changePassword}>
              <input type="text" name="username" autoComplete="username" defaultValue={p.user.username} hidden />
              <Label htmlFor="current">{t('profile.current_password')}</Label>
              <Input id="current" name="current" type="password" autoComplete="current-password" required />
              <NewPassword name="new" label={t('profile.new_password')} />
              <Button type="submit">❯ {t('profile.change_password')}</Button>
            </form>
          </section>
        </div>
      </section>
    </>
  )
}
