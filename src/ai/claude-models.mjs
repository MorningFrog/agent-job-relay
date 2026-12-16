import { query } from '@anthropic-ai/claude-agent-sdk'

let end
const done = new Promise(resolve => { end = resolve })
async function* input() { await done }
const client = query({
  prompt: input(),
  options: { pathToClaudeCodeExecutable: process.argv[1], tools: [], persistSession: false }
})
try {
  console.log(JSON.stringify(await client.supportedModels()))
} finally {
  end()
  client.close()
}
