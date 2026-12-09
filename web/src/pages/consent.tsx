import { useQuery, useSuspenseQuery } from '@tanstack/react-query'
import { act, api, sessionQuery } from '../api'
import { useTr } from '../i18n'
import { Check, X } from 'lucide-react'
import { Button } from '../components/ui/button'
import { useTitle } from '../ui'

const PARAMS = ['response_type', 'client_id', 'redirect_uri', 'code_challenge', 'code_challenge_method', 'state']

/** The OAuth consent screen: an MCP or API client asks to act as the signed-in user. The query
 * is read raw from the address so every parameter (state above all) goes back unchanged. */
export function Consent() {
  const { t } = useTr()
  useTitle(t('oauth.title'))
  const search = location.search
  const params = new URLSearchParams(search)
  const request = Object.fromEntries(PARAMS.map((k) => [k, params.get(k) ?? '']))
  const client = useSuspenseQuery({ queryKey: ['consent', search], queryFn: () => api<{ client_name: string }>('/oauth/authorize' + search) }).data
  const me = useQuery(sessionQuery).data?.user?.display_name
  const decide = (approve: boolean) =>
    act(api<{ redirect: string }>('/oauth/authorize', { method: 'POST', body: { ...request, approve } }).then(({ redirect }) => location.assign(redirect)))
  return (
    <section className="hero split">
      <div>
        <p className="eyebrow">{t('oauth.title')}</p>
        <h1 className="display">{t('oauth.headline')}</h1>
      </div>
      <div className="pane">
        <h2 className="pane-title">{client.client_name}</h2>
        <p>
          <strong>{client.client_name}</strong> {t('oauth.ask')} <strong>{me}</strong>.
        </p>
        <p className="dim">└ {t('oauth.scope')}</p>
        <div className="row">
          <Button type="button" onClick={() => decide(true)}>
            <Check />
            {t('oauth.approve')}
          </Button>
          <Button type="button" variant="outline" onClick={() => decide(false)}>
            <X />
            {t('oauth.deny')}
          </Button>
        </div>
      </div>
    </section>
  )
}
