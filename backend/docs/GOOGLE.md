# Setting up "Sign in with Google"

You need a Google account and about ten minutes. It is free. Without it people sign in with a code by email, and the application hides the Google button.

The names of the pages below can change. If one is missing, search for the word in bold in the search field at the top of the Google Cloud console.

## 1. A project

1. Open <https://console.cloud.google.com> and sign in.
2. Open the list of projects at the top left and choose **New project**. Name it `inupm`, and create it.
3. Make sure that `inupm` is the chosen project from here on.

## 2. What people see when they sign in

1. Open the menu, **APIs & Services**, **OAuth consent screen**. It leads to **Google Auth Platform**. Choose **Get started**.
2. App name: `inupm`. Support email: yours.
3. Audience: **External**, so that people outside of your company can sign in too.
4. Contact: your address. Agree to the policy and create it.
5. Under **Data access** nothing has to be added. The server only asks for `openid`, `email`, and `profile`, which need no review by Google.

## 3. The client

1. Under **Clients** choose **Create client**.
2. Application type: **Web application**. Not "Desktop app": Google answers to the server, not to the application.
3. Name: `inupm server`.
4. **Authorized JavaScript origins** stays empty.
5. Under **Authorized redirect URIs** add the value of `INUPM_PUBLIC_URL` followed by `/v1/google/callback`, exactly, without a slash at the end:

   | Where | Address |
   | --- | --- |
   | On your computer | `http://127.0.0.1:8787/v1/google/callback` |
   | On a server | `https://your-domain/v1/google/callback` |

   Google accepts `http` only for your own computer. You can add both.
6. Create it. Copy the client ID and the client secret right away, because the secret may be shown only once.

## 4. Into `.env`

```bash
GOOGLE_CLIENT_ID=      # the client ID, ends in .apps.googleusercontent.com
GOOGLE_CLIENT_SECRET=  # the client secret
```

Both or neither: with only one of them the server does not start. The secret belongs into `.env` only, never into the repository, the application, or a chat. If it ever gets out, make a new one on the page of the client and delete the old one.

Start the server again. The Google button appears in the application.

## 5. Letting everyone in

While the publishing status under **Audience** is **Testing**, only the people on the list of test users can sign in. Add yourself there to try it. When it works, choose **Publish app**. Without a logo Google asks for no review.

## If it does not work

| What you see | Why |
| --- | --- |
| `redirect_uri_mismatch` at Google | The address in step 3.5 is not exactly `INUPM_PUBLIC_URL` plus `/v1/google/callback`. A change can take some minutes |
| "Access blocked" at Google | The status is **Testing** and the person is not on the list |
| No Google button | The server runs without `GOOGLE_CLIENT_ID`, or it was not started again |
| Back in the application, but not signed in | The log of the server says why, after "signing in with Google failed". "it did not take the code" usually means a wrong client secret |
| An address of a company is refused, and the log says "it does not vouch for the address" | Google does not run the mailbox of that address, so it cannot know who has it today. Only Gmail and Google Workspace count. Signing in with a code works |
| An address is refused that works with a code | It belongs to an inupm account that is linked to another Google account. Signing in with a code still works |
