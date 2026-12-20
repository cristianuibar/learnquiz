export function northwindVars(mode: '--local' | '--remote', env: Record<string, string | undefined>) {
  const vars: Record<string, string> = {}
  for (const key of ['LLM_PROFILE', 'LLM_BASE_URL', 'LLM_MODEL', 'LLM_API_KEY', 'BASETEN_API_KEY', 'JOB_MODELS']) {
    if (env[key]) vars[key] = env[key]
  }
  if (mode === '--local') vars.COMPANY_GENERATION_ENABLED = 'true'
  return vars
}
