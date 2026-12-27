// HTTP client for the versioned API. Errors carry the server's stable code and the
// correlation id, so a failure shown in the UI can be matched to a log line.

const BASE = '/api/v1';

export class ApiError extends Error {
  constructor(status, body, correlationId) {
    super(body?.error?.message || `HTTP ${status}`);
    this.status = status;
    this.code = body?.error?.code || 'http_error';
    this.issues = body?.error?.issues || [];
    this.correlationId = correlationId;
  }
}

export const lastRequest = { correlationId: '', at: null };

async function request(method, path, { body, raw, query } = {}) {
  let url = path.startsWith('/') && !path.startsWith(BASE) ? BASE + path : path;
  if (query) {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(query)) if (value !== '' && value !== null && value !== undefined && value !== false) params.set(key, value);
    const text = params.toString();
    if (text) url += `?${text}`;
  }
  const init = { method, headers: {} };
  if (raw) init.body = raw;
  else if (body !== undefined) { init.body = JSON.stringify(body); init.headers['content-type'] = 'application/json'; }
  const response = await fetch(url, init);
  lastRequest.correlationId = response.headers.get('x-correlation-id') || '';
  lastRequest.at = new Date();
  if (response.status === 204) return null;
  const isJson = (response.headers.get('content-type') || '').includes('json');
  const payload = isJson ? await response.json() : null;
  if (!response.ok) throw new ApiError(response.status, payload, lastRequest.correlationId);
  return payload;
}

export const api = {
  get: (path, query) => request('GET', path, { query }),
  post: (path, body, query) => request('POST', path, { body: body ?? {}, query }),
  put: (path, body) => request('PUT', path, { body }),
  delete: (path) => request('DELETE', path),
  upload: (file) => request('POST', '/media', { raw: file, query: { name: file.name } }),
};

export function mediaUrl(file) {
  if (!file?.sha256) return '';
  const extension = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/webp': 'webp', 'image/gif': 'gif', 'image/svg+xml': 'svg' }[file.mime] || 'bin';
  return `/media/${file.sha256}.${extension}`;
}
