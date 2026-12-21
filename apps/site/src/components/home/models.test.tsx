import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'
import { githubUrl } from '../../site-config'
import { Models } from './models'

function render() {
  const container = document.createElement('div')
  container.innerHTML = renderToStaticMarkup(<Models />)
  document.body.replaceChildren(container)
  return container
}

function pairs(list: Element) {
  return [...list.querySelectorAll(':scope > div')].map((row) => [
    row.querySelector(':scope > dt')?.textContent,
    row.querySelector(':scope > dd')?.textContent,
  ])
}

it('is one section labelled by its heading', () => {
  const container = render()
  const sections = container.querySelectorAll('section')
  expect(sections).toHaveLength(1)
  const heading = document.getElementById(sections[0].getAttribute('aria-labelledby')!)!
  expect(heading.tagName).toBe('H2')
  expect(heading.textContent).toBe('Built around your documents. Open source.')
})

it('presents ChatGPT plan usage as planned, not as available', () => {
  const plan = pairs(render().querySelector('dl')!).find(([term]) => term === 'Your ChatGPT plan')!
  expect(plan[1]).toContain('not available yet')
  expect(plan[1]).toContain('you will be able to use your own ChatGPT subscription')
})

it('describes the open-source options and links to the repository', () => {
  const container = render()
  const licence = [...container.querySelectorAll('h3')].find((h) => h.textContent === 'MIT licensed')!
  expect(licence).toBeDefined()
  expect(pairs(container.querySelectorAll('dl')[1])).toEqual([
    ['Hosted', 'Run by us at learnquiz.com.'],
    ['Local', 'On your own computer, with a model server you provide.'],
  ])
  const link = [...container.querySelectorAll('a')].find((a) => a.textContent?.trim() === 'View on GitHub')!
  expect(link.getAttribute('href')).toBe(githubUrl)
  expect(link.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true')
})
