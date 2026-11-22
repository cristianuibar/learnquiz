const BACKOFF_MS = [250, 1000, 4000]

export async function retryDb<T>(query: () => PromiseLike<T>): Promise<T> {
  for (const wait of BACKOFF_MS) {
    try {
      return await query()
    } catch (e) {
      console.warn('database query failed, retrying', e instanceof Error ? e.message : e)
      await new Promise((r) => setTimeout(r, wait))
    }
  }
  return query()
}
