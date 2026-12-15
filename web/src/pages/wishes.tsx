import { useSuspenseQuery } from '@tanstack/react-query'
import { list } from '../api'
import { ExternalLink } from 'lucide-react'
import { useState } from 'react'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '../components/ui/alert-dialog'
import { useTitle, useTr } from '../i18n'
import { Check, Crumbs, Field, OpenButton, Rows, sum, Toolbar, Totals, useDrafts, useFilters, type Col } from '../ui'
import { AlertDialogClose } from '@ui-sdk/react/alert-dialog'

/** Things someone wants to buy. */
export function Wishes() {
  const { t, money } = useTr()
  useTitle(t('wishes.title'))
  const f = useFilters()
  const wishes = useSuspenseQuery(list('wishes', { search: f.q })).data.data
  const drafts = useDrafts()
  // The link about to open, asked first: it leaves the app.
  const [leaving, setLeaving] = useState<string>()
  const cols: Col[] = [
    {
      head: t('wishes.bought'),
      hidden: true,
      className: 'check-cell',
      cell: (w, ctx) => !ctx.draft && <Check checked={w.bought} label={t('wishes.bought') + ': ' + w.item} onToggle={() => ctx.save({ bought: !w.bought })} />,
    },
    { head: t('wishes.item'), cell: (w, ctx) => <Field row={w} field="item" ctx={ctx} label={t('wishes.item')} placeholder={t('wishes.item')} className="ink" /> },
    {
      head: t('wishes.link'),
      className: 'dim',
      cell: (w, ctx) => (
        <span className="name-cell">
          <Field row={w} field="link" ctx={ctx} label={t('wishes.link')} placeholder="https://…" />
          {/^https?:\/\//.test(w.link ?? '') && (
            <OpenButton type="button" onClick={() => setLeaving(w.link)}>
              <ExternalLink />
              {t('ui.open')}
            </OpenButton>
          )}
        </span>
      ),
    },
    { head: t('wishes.price'), num: true, cell: (w, ctx) => <Field row={w} field="price" ctx={ctx} label={t('wishes.price')} /> },
  ]
  return (
    <>
      <section className="hero totals-hero">
        <div>
          <Crumbs current={t('wishes.title')} />
          <h1 className="display">{t('wishes.title')}</h1>
        </div>
        <Totals items={[[t('wishes.total'), money(sum(wishes.filter((w) => !w.bought), (w) => w.price ?? 0))]]} />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="wishes-title">
          <h2 className="pane-title" id="wishes-title">
            {t('wishes.all')} <span className="dim">{wishes.length}</span>
          </h2>
          <Toolbar search onNew={drafts.addTop} />
          <Rows
            resource="wishes"
            rows={wishes}
            cols={cols}
            rowClass={(w) => (w.bought ? 'done' : undefined)}
            del={(w) => ({ name: w.item })}
            drafts={drafts}
            create={{ keys: ['item'] }}
            addLabel={t('wishes.new')}
          />
        </section>
      </section>
      <AlertDialog open={!!leaving} onOpenChange={(open) => !open && setLeaving(undefined)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t('wishes.leave_title')}</AlertDialogTitle>
            <AlertDialogDescription>
              {t('wishes.leave_body')} <span className="break-all text-foreground">{leaving}</span>
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t('ui.cancel')}</AlertDialogCancel>
            {/* opened here, not by a link: closing clears the address before a link would follow it */}
            <AlertDialogClose render={<AlertDialogAction />} onClick={() => window.open(leaving, '_blank', 'noopener,noreferrer')}>
              <ExternalLink />
              {t('ui.open')}
            </AlertDialogClose>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  )
}
