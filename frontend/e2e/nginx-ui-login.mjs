import { constants, publicEncrypt, randomUUID } from 'node:crypto'

const baseURL = (process.env.DEPLJ_NGINX_UI_BASE_URL || 'http://127.0.0.1:8087').replace(/\/$/, '')
const username = process.env.DEPLJ_NGINX_UI_USERNAME || 'deplj-contract'
const password = process.env.DEPLJ_NGINX_UI_PASSWORD || 'deplj-contract-only-password'

const keyResponse = await fetch(`${baseURL}/api/crypto/public_key`, {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ timestamp: Math.floor(Date.now() / 1000), fingerprint: randomUUID() }),
})
if (!keyResponse.ok) throw new Error(`Nginx UI public key request failed with ${keyResponse.status}`)
const key = await keyResponse.json()
const encrypted = publicEncrypt({
  key: key.public_key,
  padding: constants.RSA_PKCS1_PADDING,
}, Buffer.from(JSON.stringify({ name: username, password, otp: '', recovery_code: '' }))).toString('base64')

const loginResponse = await fetch(`${baseURL}/api/login`, {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ encrypted_params: encrypted }),
})
const login = await loginResponse.json().catch(() => ({}))
if (!loginResponse.ok || !login.token) {
  throw new Error(`Nginx UI login failed with ${loginResponse.status}: ${login.message || 'token missing'}`)
}
process.stdout.write(login.token)
