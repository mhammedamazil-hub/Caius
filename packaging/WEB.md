# Caius web version

Needs Node.js 22 and PostgreSQL. Chats run with the models each visitor connects: an API key, a model on
their own computer, or their plan through Caius Link. Without one, replies are samples.

Start: `DATABASE_URL=... PORT=3000 node server.js`. The tables are made on the first request.

Serve it over HTTPS. Provider keys and Composio sign-ins are stored encrypted, and the key that opens them is made
from a cookie of the visitor's browser. Set `CAIUS_SECRET` to a long random text to mix a secret of the server into
that key as well. Changing it later signs everyone out.
