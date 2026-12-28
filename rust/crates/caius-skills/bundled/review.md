---
name: review
description: Reviews a diff by risk. Use after changes to normal or sensitive code, or when asked for a review.
---

1. Get the diff with `git_diff`.
2. Sort changes: docs and comments need no review; normal code needs a read; auth, payments, permissions, crypto and migrations need a careful read and human approval.
3. Look for: wrong logic, missing error handling, races, injection, leaked secrets, weakened tests, duplicate helpers.
4. Report each finding as: file and line, what is wrong, how it fails, suggested fix. Most serious first.
5. Say plainly when you found nothing. Do not invent findings.
