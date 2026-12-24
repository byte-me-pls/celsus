# Supabase

This directory holds the local configuration for your Supabase project, along with the migrations, functions, and seed data you add over time. Commit it to version control, but leave out local CLI state such as `.temp/` and any file with secrets, like `functions/.env`.

Run `supabase --help` to see what the CLI can do, or read the [local development guide](https://supabase.com/docs/guides/local-development).

[Supabase](https://supabase.com) is an open source Postgres development platform.

## Celsus

- `migrations/`: the reader's allowance (characters left to translate, free each month and bought) and the record
  of what was translated. A reader may read their own rows and nothing else; only the `translate` function, with
  the service role, takes and gives back characters.
- `functions/translate/`: Celsus's own translation provider, an OpenAI-compatible endpoint the app's engine talks
  to with the reader's access token. It accepts nothing but the engine's translation requests, chooses the model
  and how much it may write, takes characters before asking the model and gives them back if it fails.
- `functions/purchases/`: RevenueCat's webhook. A pack bought (`celsus_pages_1000`) adds 1,000 pages to what
  the reader bought; a month of the plan (`celsus_monthly_1000`) gives 1,000 pages until it ends; the plan's
  end, and a pack paid back, take them away. Each event counts once.
- `templates/code.html`: the sign-in email, with a code rather than a link.

Tests:

```sh
supabase/tests/run.sh                                   # the database code, on a throwaway Postgres
deno test supabase/functions/translate/handler_test.ts  # the translation function
deno test supabase/functions/purchases/handler_test.ts  # the purchases webhook
supabase/tests/e2e.sh                                   # all of it, on a local Supabase (needs Docker)
```

The function needs its model set once per project:

```sh
supabase secrets set UPSTREAM_URL=https://api.openai.com/v1 UPSTREAM_MODEL=<model> UPSTREAM_KEY=<key>
supabase functions deploy translate
supabase db push
```

Before there is a key, the function can answer itself, to try the whole path with a real project: sign-in, the
allowance, purchases. It gives the text back with accents on its vowels, as the test provider does, and takes
the reader's characters as a model would. Set the three secrets above when the key is there.

```sh
supabase secrets set UPSTREAM_URL=stand-in
supabase functions deploy translate
```

And, for purchases, the secret RevenueCat is set to send (in RevenueCat: Integrations, Webhooks, with the
Authorization header `Bearer <secret>` and the address `https://<project>.supabase.co/functions/v1/purchases`):

```sh
supabase secrets set REVENUECAT_WEBHOOK_SECRET=<secret>
supabase functions deploy purchases --no-verify-jwt
```

The app is pointed at a project at build time with `EXPO_PUBLIC_SUPABASE_URL` and
`EXPO_PUBLIC_SUPABASE_ANON_KEY` (in `mobile/app/.env`, which is not committed).
