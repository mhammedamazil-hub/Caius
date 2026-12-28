---
name: security-check
description: Checks an app for common security mistakes. Use before deploying, or when asked whether an app is safe.
---

Check each item in the code and report: pass, fail (file and line), or not applicable.

- API keys stay on the server; any key that was ever in frontend code is revoked
- Test admin accounts are removed
- Prices and roles from the browser are never trusted
- Row-level security where the database supports it
- Rate limits exist
- CORS is narrow
- Inputs are validated and sanitized
- Passwords are hashed with a slow password hash
- Race conditions use atomic updates or row locks
- Queried columns have indexes
- A rollback exists and was tested

You cannot verify revoked keys or tested rollbacks from code. Ask the user about those.
