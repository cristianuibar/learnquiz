import { githubUrl } from '../../site-config'
import { Icon } from '../ui/icon'

const features = [
  ['Your documents', 'Questions come from the SOPs you upload, and explanations quote them.'],
  ['Session order', 'Each session mixes due reviews with new concepts.'],
  ['Your ChatGPT plan', 'Planned, not available yet: you will be able to use your own ChatGPT subscription for the AI features.'],
] as const

const hosting = [
  ['Hosted', 'Run by us at learnquiz.com.'],
  ['Local', 'On your own computer, with a model server you provide.'],
] as const

export function Models() {
  return (
    <section className="section" aria-labelledby="lqs-models">
      <div className="wrap">
        <h2 id="lqs-models" className="h-section max-w-[760px]">Built around your documents. Open source.</h2>
        <div className="models-grid">
          <dl className="models">
            {features.map(([name, detail]) => (
              <div key={name}>
                <dt>{name}</dt>
                <dd>{detail}</dd>
              </div>
            ))}
          </dl>
          <div className="oss">
            <h3 className="t-title2">MIT licensed</h3>
            <dl className="oss-list">
              {hosting.map(([term, detail]) => (
                <div key={term}>
                  <dt className="t-label">{term}</dt>
                  <dd>{detail}</dd>
                </div>
              ))}
            </dl>
            <a className="btn btn-secondary" href={githubUrl}>
              View on GitHub
              <Icon name="arrow-up-right" size={18} />
            </a>
          </div>
        </div>
      </div>
    </section>
  )
}
