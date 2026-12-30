# "Sign in with Google" for Google Drive sync

A build of OpenGlossa that carries its own Google client signs in to Google Drive with one button. A build without it (your
own, or a fork's) asks each person for their own client, as `plugins/googledrive/README.md` describes.

## Registering the client (once, by the project's owner)

1. Open [console.cloud.google.com](https://console.cloud.google.com/projectcreate) and make a project called OpenGlossa.
2. [Enable the Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com) for that project.
3. [Google Auth platform](https://console.cloud.google.com/auth/overview): Get started. App name OpenGlossa, your email,
   audience **External**, a contact email, agree, Create.
4. [Data Access](https://console.cloud.google.com/auth/scopes): Add or remove scopes, tick only `.../auth/drive.file`, Save.
5. [Audience](https://console.cloud.google.com/auth/audience): **Publish app**. Left in Testing, each sign-in ends after 7 days.
6. [Clients](https://console.cloud.google.com/auth/clients): Create client, type **Desktop app**, Create. Copy the client ID
   and the client secret (Google shows the whole secret only at this moment).
7. In the GitHub repository, Settings, Secrets and variables, Actions, add `GLOSSA_GOOGLE_CLIENT_ID` and
   `GLOSSA_GOOGLE_CLIENT_SECRET`.

Builds made after that have the button. Never write either value in the source.

To build one yourself with a client, set the same two environment variables before running the build script.

## What Google's rules mean here (checked 30 December 2026)

- `drive.file` is not one of Google's sensitive or restricted scopes, so it needs no security review.
  [Brand verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/brand-verification),
  which shows the app's name and logo on Google's page, needs a home page and a privacy page on a domain you own. It can
  wait.
- A desktop client's secret [is not treated as confidential](https://developers.google.com/identity/protocols/oauth2/native-app):
  it can be read out of any copy of the app. Google's [policy](https://developers.google.com/identity/protocols/oauth2/policies)
  still says not to commit it, so it lives in the build's secrets.
- The same policy asks for a separate client for each platform. The Android app uses the desktop client, with Google's answer
  returning to `127.0.0.1`, because Google's
  [Android clients no longer allow that](https://developers.google.com/identity/protocols/oauth2/resources/loopback-migration)
  and their replacement is a library in Google Play services, which is not open source. Google could one day refuse this; the
  phone would then need that library.
