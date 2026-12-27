import React from 'react'
import { createInertiaApp } from '@inertiajs/react'
import { createRoot } from 'react-dom/client'

function Home() {
  return <main><h1>Learn Quiz</h1></main>
}

createInertiaApp({
  resolve: name => ({ Home })[name],
  setup({ el, App, props }) {
    createRoot(el).render(<App {...props} />)
  },
})
