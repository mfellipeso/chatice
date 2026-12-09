import { useSuspenseQuery } from '@tanstack/react-query'
import { useNavigate } from '@tanstack/react-router'
import { Eye, EyeOff, X } from 'lucide-react'
import { useState } from 'react'
import { toast } from 'sonner'
import { act, api, ApiError, queryClient, sessionQuery, setupQuery, write, type User } from '../api'
import { Button } from '../components/ui/button'
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '../components/ui/dialog'
import { Input } from '../components/ui/input'
import { Label } from '../components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '../components/ui/select'
import { Switch } from '../components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '../components/ui/table'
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
  const submit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const f = Object.fromEntries(new FormData(e.currentTarget))
    if (f.password !== f.confirm) return toast.error(t('admin.password_mismatch'))
    try {
      const s = await api<{ user: User }>('/setup', { method: 'POST', body: f })
      queryClient.setQueryData(setupQuery.queryKey, { needed: false })
      queryClient.setQueryData(sessionQuery.queryKey, s)
      await navigate({ to: '/admin' })
    } catch (err) {
      toast.error(err instanceof ApiError && err.status === 409 ? t('setup.done') : (err as Error).message)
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
        <form className="stack" onSubmit={submit}>
          <Label htmlFor="username">{t('admin.username')}</Label>
          <Input id="username" name="username" type="text" autoComplete="username" autoCapitalize="none" spellCheck={false} pattern="[a-z0-9._\-]+" required autoFocus />
          <Label htmlFor="display_name">{t('admin.display_name')}</Label>
          <Input id="display_name" name="display_name" type="text" autoComplete="name" required />
          <LocaleSelect label={t('admin.locale')} value="pt-BR" />
          <PronounSelect value="" />
          <NewPassword name="password" label={t('login.password')} />
          <Button type="submit">❯ {t('setup.submit')}</Button>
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
  const [adding, setAdding] = useState(false)
  return (
    <>
      <section className="hero">
        <p className="eyebrow">{t('admin.title')}</p>
        <h1 className="display">{t('admin.headline')}</h1>
      </section>
      <section className="page-block">
        <div className="panes">
          <AIPane />
          <section className="pane wide" aria-labelledby="users-title">
            <h2 className="pane-title" id="users-title">
              {t('admin.users')} <span className="dim">{users.length}</span>
            </h2>
            <Toolbar onNew={() => setAdding(true)} />
            <UserDialog open={adding} onOpenChange={setAdding} />
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead scope="col">{t('admin.username')}</TableHead>
                  <TableHead scope="col">{t('admin.display_name')}</TableHead>
                  <TableHead scope="col">{t('profile.telegram')}</TableHead>
                  <TableHead scope="col">{t('admin.locale')}</TableHead>
                  <TableHead scope="col">
                    <span className="sr-only">{t('ui.actions')}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {users.map((u) => {
                  const k = u.contacts.find((c) => c.channel === 'telegram')
                  return (
                    <TableRow key={u.id}>
                      <TableHead scope="row">
                        <span className="dot ok" aria-hidden="true">
                          ●
                        </span>{' '}
                        {u.username} {u.admin && <span className="dim">· {t('admin.is_admin')}</span>}
                      </TableHead>
                      <TableCell>{u.display_name}</TableCell>
                      <TableCell>
                        {k ? (
                          <>
                            +{k.phone} <span className="dim">{k.verified ? '✓ ' + t('profile.verified') : t('profile.unconfirmed')}</span>
                          </>
                        ) : (
                          <span className="dim">—</span>
                        )}
                      </TableCell>
                      <TableCell>{u.locale}</TableCell>
                      <TableCell>{u.id !== me?.id && <Delete label={t('ui.delete') + ': ' + u.username} onDelete={() => act(write('DELETE', '/admin/users/' + u.id))} />}</TableCell>
                    </TableRow>
                  )
                })}
              </TableBody>
            </Table>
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

/** A dialog's close button, named in the reader's language. */
function CloseButton() {
  const { t } = useTr()
  return (
    <DialogClose asChild>
      <Button type="button" variant="ghost" size="icon" className="absolute top-3 right-3" aria-label={t('ui.close')}>
        <X />
      </Button>
    </DialogClose>
  )
}

/** Registers a household member. */
function UserDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const { t } = useTr()
  const [busy, setBusy] = useState(false)
  const create = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const f = Object.fromEntries(new FormData(e.currentTarget))
    if (f.password !== f.confirm) return toast.error(t('admin.password_mismatch'))
    setBusy(true)
    try {
      await write('POST', '/admin/users', f)
      toast.success(t('admin.user_created'))
      onOpenChange(false)
    } catch (err) {
      toast.error(err instanceof ApiError && err.status === 409 ? t('admin.username_taken') : (err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>{t('admin.new_user')}</DialogTitle>
          <DialogDescription>{t('admin.new_user_intro')}</DialogDescription>
        </DialogHeader>
        <form className="stack" onSubmit={create}>
          <Label htmlFor="username">{t('admin.username')}</Label>
          <Input id="username" name="username" type="text" autoComplete="off" autoCapitalize="none" spellCheck={false} pattern="[a-z0-9._\-]+" required />
          <p className="hint dim">{t('admin.username_hint')}</p>
          <Label htmlFor="display_name">{t('admin.display_name')}</Label>
          <Input id="display_name" name="display_name" type="text" autoComplete="off" required />
          <Label htmlFor="telegram">{t('profile.telegram')}</Label>
          <Input id="telegram" name="telegram" type="tel" inputMode="tel" autoComplete="off" placeholder="5511987654321" />
          <p className="hint dim">{t('admin.telegram_hint')}</p>
          <LocaleSelect label={t('admin.locale')} value="pt-BR" />
          <PronounSelect value="" />
          <NewPassword name="password" label={t('admin.initial_password')} />
          <p className="hint dim">{t('admin.password_hint')}</p>
          <Button type="submit" disabled={busy}>
            ❯ {t('admin.create')}
          </Button>
        </form>
        {/* last, so the dialog focuses its first field */}
        <CloseButton />
      </DialogContent>
    </Dialog>
  )
}

/** A saved secret as a filled field shows it: dots and its last characters. */
const masked = (hint: string) => '•'.repeat(12) + hint

const icon = (id: string) => '/providers/' + id + '.svg'

/** The AIs the admin added: one marked is the one the assistant answers with. */
function AIPane() {
  const { t } = useTr()
  const s = useSuspenseQuery(settingsQuery).data
  const [adding, setAdding] = useState(false)
  const change = async (method: string, path: string, body?: unknown) => {
    try {
      queryClient.setQueryData(settingsQuery.queryKey, await api<Settings>(path, { method, body }))
    } catch (err) {
      toast.error(err instanceof ApiError && err.status === 422 ? t('ai.check_failed') + ' (' + err.message + ')' : (err as Error).message)
    }
  }
  const name = (id: string) => s.providers.find((p) => p.id === id)?.name ?? id
  return (
    <section className="pane wide" aria-labelledby="ai-title">
      <h2 className="pane-title" id="ai-title">
        {t('ai.title')} <span className="dim">{s.ais.length}</span>
      </h2>
      <Toolbar onNew={() => setAdding(true)} />
      {s.ais.length === 0 ? (
        <p className="warn empty">{t('ai.none')}</p>
      ) : (
        <Table className="rows">
          <TableHeader>
            <TableRow>
              <TableHead scope="col" className="check-cell">
                <span className="sr-only">{t('ai.in_use')}</span>
              </TableHead>
              <TableHead scope="col">{t('ai.provider')}</TableHead>
              <TableHead scope="col">{t('ai.model')}</TableHead>
              <TableHead scope="col">{t('ai.key')}</TableHead>
              <TableHead scope="col">
                <span className="sr-only">{t('ui.actions')}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {s.ais.map((a) => (
              <TableRow key={a.id}>
                <TableCell className="check-cell">
                  <Check
                    checked={a.active}
                    label={t('ai.in_use') + ': ' + name(a.provider) + ' ' + a.model}
                    onToggle={() => (a.active ? Promise.resolve() : change('PUT', '/admin/ais/active', { id: a.id }))}
                  />
                </TableCell>
                <TableHead scope="row">
                  <span className="provider-name">
                    <img className="provider-icon" src={icon(a.provider)} width="20" height="20" alt="" />
                    {name(a.provider)}
                  </span>
                </TableHead>
                <TableCell>
                  <code>{a.model}</code>
                </TableCell>
                <TableCell className="dim">{a.key_set ? masked(a.key_hint) : '—'}</TableCell>
                <TableCell>{!a.active && <Delete label={t('ui.delete') + ': ' + a.model} onDelete={() => change('DELETE', '/admin/ais/' + a.id)} />}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <AIDialog settings={s} open={adding} onOpenChange={setAdding} />
    </section>
  )
}

function AIDialog({ settings, open, onOpenChange }: { settings: Settings; open: boolean; onOpenChange: (open: boolean) => void }) {
  const { t } = useTr()
  const [provider, setProvider] = useState(settings.providers[0].id)
  const [busy, setBusy] = useState(false)
  const chosen = settings.providers.find((p) => p.id === provider)!
  const submit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const f = Object.fromEntries(new FormData(e.currentTarget))
    setBusy(true)
    try {
      queryClient.setQueryData(settingsQuery.queryKey, await api<Settings>('/admin/ais', { method: 'POST', body: f }))
      toast.success(t('ai.added'))
      onOpenChange(false)
    } catch (err) {
      toast.error(err instanceof ApiError && err.status === 422 ? t('ai.check_failed') + ' (' + err.message + ')' : (err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent showCloseButton={false}>
        <DialogHeader>
          <DialogTitle>{t('ai.add')}</DialogTitle>
          <DialogDescription>{t('ai.intro')}</DialogDescription>
        </DialogHeader>
        <form className="stack" onSubmit={submit}>
          <Label htmlFor="ai-provider">{t('ai.provider')}</Label>
          <Select name="provider" value={provider} onValueChange={setProvider}>
            <SelectTrigger id="ai-provider" className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {settings.providers.map((p) => (
                <SelectItem key={p.id} value={p.id}>
                  <img className="provider-icon" src={icon(p.id)} width="20" height="20" alt="" />
                  {p.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Label htmlFor="ai-model">{t('ai.model')}</Label>
          <Input key={provider} id="ai-model" name="model" type="text" autoComplete="off" spellCheck={false} defaultValue={chosen.model} placeholder={chosen.model} />
          <p className="hint dim">{t('ai.model_hint')}</p>
          <Label htmlFor="ai-key">{t('ai.key')}</Label>
          <Secret id="ai-key" name="api_key" placeholder={t('ai.key_paste')} required />
          <p className="hint dim">{t('ai.key_hint')}</p>
          <Button type="submit" disabled={busy}>
            {busy ? t('ai.checking') : '❯ ' + t('ai.save')}
          </Button>
        </form>
        {/* last, so the dialog focuses its first field */}
        <CloseButton />
      </DialogContent>
    </Dialog>
  )
}

/** A key or token field: hidden by default, with a button to show what was pasted. */
function Secret({ id, name, placeholder, required }: { id: string; name: string; placeholder: string; required?: boolean }) {
  const { t } = useTr()
  const [shown, setShown] = useState(false)
  return (
    <div className="relative">
      <Input id={id} name={name} type={shown ? 'text' : 'password'} autoComplete="off" spellCheck={false} placeholder={placeholder} required={required} className="pr-10" />
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        className="absolute top-1/2 right-1 -translate-y-1/2 text-muted-foreground aria-pressed:text-brand"
        aria-pressed={shown}
        aria-label={t('ui.show_secret')}
        onClick={() => setShown(!shown)}
      >
        {shown ? <EyeOff /> : <Eye />}
      </Button>
    </div>
  )
}

/** The Telegram bot: a switch to run it, and its token, checked with Telegram before it is kept. */
function TelegramPane() {
  const { t } = useTr()
  const s = useSuspenseQuery(settingsQuery).data.telegram
  const [busy, setBusy] = useState(false)
  const send = async (path: string, body: unknown, form?: HTMLFormElement) => {
    setBusy(true)
    try {
      queryClient.setQueryData(settingsQuery.queryKey, await api<Settings>(path, { method: 'PUT', body }))
      if (form) {
        form.reset()
        toast.success(t('bot.token_saved'))
      }
    } catch (err) {
      toast.error(err instanceof ApiError && err.status === 422 ? t('bot.refused') + ' (' + err.message + ')' : (err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="pane" aria-labelledby="telegram-title">
      <h2 className="pane-title" id="telegram-title">
        {t('profile.telegram')}
      </h2>
      <Label className="switch-row">
        <Switch checked={s.enabled} disabled={!s.token_set || busy} onCheckedChange={(enabled) => send('/admin/telegram/enabled', { enabled })} />
        <span>
          {s.enabled ? t('bot.on') : t('bot.off')}
          {s.bot && <span className="dim"> · @{s.bot}</span>}
        </span>
      </Label>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          send('/admin/telegram', { token: new FormData(e.currentTarget).get('token') }, e.currentTarget)
        }}
      >
        <Label htmlFor="telegram-token">{t('bot.token')}</Label>
        <Secret id="telegram-token" name="token" placeholder={s.token_set ? masked(s.token_hint) : '123456:ABC…'} required />
        <p className="hint dim">{t('bot.token_hint')}</p>
        <Button type="submit" disabled={busy}>
          ❯ {t('ai.save')}
        </Button>
      </form>
    </section>
  )
}
