# Going live

What the app needs from outside, in the order to do it. The code for all of it is there and tested; these are
the accounts and settings only their owner can make. Nothing here goes into the repository: keys are set as
Supabase secrets, in `app/.env` (not committed), or in the environment of the build.

## 1. Supabase

1. Make a project. From the repository's root:

   ```sh
   supabase link --project-ref <ref>
   supabase db push
   supabase functions deploy translate
   supabase functions deploy purchases --no-verify-jwt
   ```

2. Translation. Without a key yet, let the function answer itself (accents on the vowels, the allowance counted
   as usual):

   ```sh
   supabase secrets set UPSTREAM_URL=stand-in
   ```

   With the key:

   ```sh
   supabase secrets set UPSTREAM_URL=https://api.openai.com/v1 UPSTREAM_MODEL=<model> UPSTREAM_KEY=<key>
   ```

   Secrets take effect at once; nothing is deployed again and the app does not change.

3. Sign-in by email. Authentication, Emails: set the "Confirm signup" and "Magic Link" templates to `supabase/templates/code.html`,
   so the email carries a code. Supabase's own mail server sends a couple of emails an hour: for more than a
   trial, give the project an SMTP server of its own (Authentication, SMTP settings).

4. Put the project's address and anon key in `app/.env` (copy `app/.env.example`).

## 2. The stores and RevenueCat

1. Play Console: make the app `app.celsus.mobile` and two products with exactly these ids: the consumable
   `celsus_pages_1000` and the subscription `celsus_monthly_1000`.
2. RevenueCat: make a project, add the Play app, import the two products and put them in the current offering.
   Put the public SDK key in `app/.env` (`EXPO_PUBLIC_REVENUECAT_ANDROID_KEY`).
3. RevenueCat, Integrations, Webhooks: the address `https://<project>.supabase.co/functions/v1/purchases`, the
   Authorization header `Bearer <secret>`, with a secret of your own making, and the same secret given to
   Supabase:

   ```sh
   supabase secrets set REVENUECAT_WEBHOOK_SECRET=<secret>
   ```

   Purchases made by test accounts are ignored unless `ALLOW_SANDBOX=true` is set as well; set it for the
   closed test and take it away before the release.

## 3. The build

The release build and its signing are in `README.md` (Release builds). The store's texts and the privacy
policy are in `store/`; the policy has to be reachable at an address of its own for the Play listing.

## What to try before the release

- Sign in with a code, translate a few pages, and see the pages left go down in Account.
- Buy the pack with a test account and see the pages go up within a minute.
- Delete the account from the app.
