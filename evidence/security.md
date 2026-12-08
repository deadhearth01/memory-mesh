# generated 2026-12-08T17:46:32Z on Darwin arm64 by scripts/evidence.sh

| check | expected | got |
|---|---|---|
| console page from 127.0.0.1 | 200 | 200 |
| DNS-rebinding Host header (evil.example) | 403 | 403 |
| cross-origin POST (Origin: https://evil.example) | 403 | 403 |
| simple-request POST (text/plain, CSRF shape) | 415 | 415 |
| admin endpoint without console token | 403 | 403 |
| admin endpoint with console token | 200 | 200 |
| oversized body (2 MB) | 400 | 400 |
| raw email in /api/state for an HTTP agent | 0 | 0 |
| raw email in /api/state for the console | 1 | 1 |

Response headers of the console page:

    Cache-Control: no-store
    X-Frame-Options: DENY
    X-Content-Type-Options: nosniff
    Referrer-Policy: no-referrer
    Content-Security-Policy: default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'
