# generated 2026-12-08T17:46:29Z on Darwin arm64 by scripts/evidence.sh

Parda is on. Each value below was stored through `mm remember` (the same path MCP uses).
Stored locally = what stays in ~/.memorymesh/mesh.db. Agent receives = the `recall` text an MCP agent gets.

| attribute | input value | PII kinds | stored locally | agent receives |
|---|---|---|---|---|
| email | `priya.sharma@example.com` | EMAIL | `priya.sharma@example.com` | `[EMAIL_4]` |
| phone | `+91 98765 43210` | PHONE | `+91 98765 43210` | `[PHONE_1]` |
| pan_number | `ABCDE1234F` | PAN | `ABCDE1234F` | `[PAN_2]` |
| aadhaar | `2345 6789 0123` | AADHAAR | `2345 6789 0123` | `[AADHAAR_1]` |
| card | `4111 1111 1111 1111` | CARD | `4111 1111 1111 1111` | `[CARD_1]` |
| note | `Call Ravi Kumar at ravi.kumar@gmail.com before 5pm` | NAME,EMAIL | `Call Ravi Kumar at ravi.kumar@gmail.com before 5pm` | `Call [NAME_9] at [EMAIL_3] before 5pm` |
| python_version | `3.12.4` | — | `3.12.4` | `3.12.4` |
| region | `ap-south-1` | — | `ap-south-1` | `ap-south-1` |

Bare-value control (why MemoryMesh scans with the attribute as context):

- `parda redact` on `ABCDE1234F` → ABCDE1234F
- `parda redact` on `pan: ABCDE1234F` → pan: [PAN_2]
