# Connecting a GitHub repository

From then on, each push to the repository shows as a line in one channel. You need to be an owner or admin in inupm, and an admin of the repository at GitHub. It takes about three minutes.

GitHub must reach the server over HTTPS. This works with a server as in [INSTALL.md](INSTALL.md), and not with one on your own computer. The server needs no new setting.

## 1. In inupm

1. Open the menu of the workspace, **Aplikasi**.
2. Choose **GitHub**, then a channel that you can write in, and **Sambungkan**.
3. Leave the page with **Payload URL** and **Secret** open. **Petunjuk sambungan** in the menu of the connection shows it again.

## 2. At GitHub

1. Open the repository, **Settings**, **Webhooks**, **Add webhook**.
2. **Payload URL**: copy it from inupm.
3. **Content type**: choose `application/json`. GitHub offers the other one first.
4. **Secret**: copy it from inupm.
5. Leave **Enable SSL verification** on, and **Just the push event** chosen.
6. Choose **Add webhook**.

GitHub sends a first message at once. inupm then says that it is connected, within half a minute.

## Good to know

- Everyone in the channel sees the first line of each last commit, the branch, and the name of the repository. A line cannot be deleted, so keep a private repository out of a channel with guests.
- The secret is like a password: whoever has it can write lines into the channel. If it ever gets out, choose **Ganti secret** and enter the new one at GitHub.
- **Lepas** ends the connection in inupm. Delete the webhook at GitHub as well, otherwise it goes on trying.
- A connection goes on when the person who made it leaves.
- Changing `INUPM_SECRET` of the server ends every secret. Enter the new ones at GitHub.

## If nothing shows

At GitHub, open the webhook and then **Recent deliveries**. The number beside a delivery says what happened. **Redeliver** sends it again. Nothing shows twice.

| Number | Why |
| --- | --- |
| 204, but no line | It was no push to a branch with new commits, such as a tag or a deleted branch, or the same one came before |
| 404 | The secret or the address is wrong, the connection was removed, or the channel is archived |
| 413 | The push is larger than 5 MiB. Later ones work |
| 415 | The content type is not `application/json` |
| 429 | Too many pushes at once. Send it again after a minute |
| 502, 503, or "timed out" | The server was off or busy. GitHub does not try again by itself, so send it again |
