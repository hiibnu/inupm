# Installing the server on a VPS

For one small VPS that serves several companies. Plan about two hours, and a day of waiting if the domain or the mail service is new. You need to be able to open a terminal and copy commands; nothing here asks for more.

Words in capitals, such as `ADDRESS`, stand for something of yours. `chat.example.com` stands for your domain.

Every command that begins with `./inupm` runs on the VPS, in the folder `inupm/backend/deploy`. `./inupm` alone lists all of them. After signing in to the VPS again: `cd ~/inupm/backend/deploy`.

## 1. What you need

| What | Which | Costs money |
| --- | --- | --- |
| A VPS | 2 processors, 4 GB of memory, 40 GB of disk or more, a current Ubuntu LTS or Debian, a public IPv4 address, Intel/AMD or ARM | every month |
| A domain | any. A name below one that you have, such as `chat.example.com`, is enough | every year, unless you have one |
| A mail service | one that takes mails by SMTP with TLS. Codes for signing in go through it | many are free for few mails |
| A place for backups | storage that speaks S3, or another server with SSH. **Not at the same company as the VPS** if you can: then one lost account does not take both | a little every month, by size |

**Calls** need more than the rest, because the VPS sends the sound and picture of everyone to everyone else. Measured on faster processors than those of a small VPS, so take it as the best case:

| VPS | Enough for |
| --- | --- |
| 2 processors, 4 GB | everything but calls, and one call at a time with sound, or with cameras for a handful of people. During a large call the app may become slow for all |
| 4 processors, 8 GB | several calls at once, or a large one: up to 25 people, of whom 9 show their camera. Such a full call was not proven, so try it before you count on it |

Traffic: a call of two with cameras is about 2 GB an hour, one of nine with cameras up to 40 GB. Look at what the company of the VPS includes.

**Disk.** About 20 GB are for the system, the images, and building. The rest is for the database and files. Keep more than half of that free: a restore puts the backup beside the present data. Each workspace may hold 10 GB of files unless you change `INUPM_FILES_QUOTA_GB`, and below 2 GB of free disk the server takes no more files.

Anyone who can reach the server and receive a mail can sign in and make a workspace of their own. Nobody sees a workspace without being invited.

## 2. The VPS

Do this right after renting it.

1. **Sign in with an SSH key**, a file that takes the place of a password. On your computer: `ssh-keygen -t ed25519`, then give the content of `~/.ssh/id_ed25519.pub` to the company of the VPS when you order it. It tells you the address of the VPS and the name of the first user. Sign in:

   ```bash
   ssh root@ADDRESS        # or another name, such as ubuntu or debian
   ```

   If that is not `root`, it may use `sudo` already: go on with it. As `root`, make a user of your own, here `me`:

   ```bash
   apt update && apt install sudo
   adduser me              # asks for a password, which sudo wants to know later
   usermod -aG sudo me
   install -d -m 700 -o me -g me /home/me/.ssh
   install -m 600 -o me -g me ~/.ssh/authorized_keys /home/me/.ssh/
   ```

   Leave this terminal open. In a second one, `ssh me@ADDRESS` must work without the password of the user, and `sudo true` must work there. Only then turn passwords off, or you lock yourself out:

   ```bash
   echo 'PasswordAuthentication no' | sudo tee /etc/ssh/sshd_config.d/00-inupm.conf
   sudo systemctl reload ssh
   ```

2. **Security updates by themselves**, and a correct clock:

   ```bash
   sudo apt update && sudo apt upgrade
   sudo apt install unattended-upgrades git curl openssl nano
   sudo dpkg-reconfigure -plow unattended-upgrades
   timedatectl     # must say: System clock synchronized: yes
   ```

   Some updates need a restart: `sudo reboot` when `/var/run/reboot-required` exists. The server comes back by itself.

3. **Firewall.** In the panel of the company let in only these. That one is the one that counts: a firewall on the VPS such as `ufw` does not stop what Docker opens, and Docker opens all of these but 22.

   | Port | For |
   | --- | --- |
   | TCP 22 | you, by SSH |
   | TCP 80 and 443 | the app, and the certificate |
   | **UDP 7882** | sound and pictures of calls |
   | TCP 7881 | the same for people whose network blocks UDP. Slower, but it works |

   Without the last two everything works but calls. Outgoing traffic stays open.

4. **Docker**, 25 or newer with Compose 2.24 or newer. Follow <https://docs.docker.com/engine/install/> for your system, "Install using the apt repository". Then:

   ```bash
   sudo usermod -aG docker "$USER"     # sign out and in again after this
   docker compose version
   ```

   Whoever is in this group is as good as root. Add nobody else.

5. **Memory for the build.** Building takes up to 1.5 GB beside what already runs. A swap file keeps it from failing when that is not free:

   ```bash
   sudo fallocate -l 4G /swapfile && sudo chmod 600 /swapfile
   sudo mkswap /swapfile && sudo swapon /swapfile
   echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
   ```

## 3. The domain

Make one **A** record from the domain to the IPv4 address of the VPS. Make **no AAAA** record: the server is reached by IPv4 only. Wait until this, on the VPS, shows its address:

```bash
getent ahostsv4 chat.example.com
```

The address of the server is built into each app (step 6), so another domain later means a new app for everyone.

If a service such as Cloudflare manages the domain, turn its proxy off for this name. Otherwise everyone seems to come from the same few addresses, and they lock each other out.

## 4. The code and the settings

If the repository is not public, the VPS needs a key to read it: `ssh-keygen -t ed25519` there, and add the content of `~/.ssh/id_ed25519.pub` to the repository as a "deploy key" that may only read.

```bash
cd ~
git clone ADDRESS-OF-THE-REPOSITORY inupm
cd inupm/backend/deploy
./inupm init
nano .env               # Ctrl+O and Enter save, Ctrl+X leaves
```

`init` makes `.env` with four secrets. Fill in what is empty under "Needed"; the file explains each line. After a later change of `.env`, `./inupm start` brings it into effect.

**Now copy `.env` to a safe place that is not the VPS**, such as a password manager, and again after each change. `cat .env` shows it. Two of its lines matter most:

| Line | Without it |
| --- | --- |
| `RESTIC_PASSWORD` | **no backup can ever be read again**, by anyone |
| `INUPM_SECRET` | after a restore, open attempts to sign in end, and managers must renew the links of their workspaces. Nothing else is lost |

Never send anyone `.env` or the output of `docker compose config`. `./inupm status` and `./inupm logs` hold no secrets and no texts.

### Mail

Take the address, user, and password from your mail service, and write them into `INUPM_SMTP_URL` as the file shows. The service tells you which records your domain needs, so that mails do not end up as spam:

| Record | Says |
| --- | --- |
| SPF | which servers may send for the domain. Only one such record for a domain: add to an existing one |
| DKIM | the key that mails are signed with |
| DMARC | what to do with mails that fail both. Begin with `v=DMARC1; p=none` |

The address in `INUPM_MAIL_FROM` must belong to that domain.

### Google

Optional, and possible at any time later. [GOOGLE.md](GOOGLE.md) says where the two values come from. The address there is `https://YOUR-DOMAIN/v1/google/callback`.

### A place for backups

**Storage that speaks S3.** Make a bucket that is not public, and a key that may read, write, and delete only there. Fill in `RESTIC_REPOSITORY`, both keys, and the region if the company names one.

**Another server by SFTP.** `RESTIC_REPOSITORY` is `sftp:USER@OTHER-SERVER:/folder/inupm`. Make a key only for this, in `backend/deploy/ssh`, which is not part of the repository:

```bash
ssh-keygen -t ed25519 -N '' -f ssh/key
ssh-keyscan OTHER-SERVER > ssh/known_hosts
cat ssh/key.pub      # belongs into ~/.ssh/authorized_keys on the other server
chmod 711 ssh && chmod 644 ssh/known_hosts
sudo chown 10001 ssh/key      # the user inside of the container, who alone may read it
```

`ssh-keygen -lf ssh/known_hosts` shows the fingerprint, which must be the one that the other server really has. If it listens on another port, such as 2222: `ssh-keyscan -p 2222`, and `sftp://USER@OTHER-SERVER:2222//folder/inupm` with two slashes before the folder.

Without a place the server runs, and says at each start that there is no backup. Do not let others use it like that.

## 5. Start

```bash
./inupm start
```

The first time builds the server, which takes 10 to 40 minutes. It ends with `It runs.`, or with why it does not. Then look:

```bash
./inupm status
./inupm logs caddy          # "certificate obtained successfully"
curl -i https://chat.example.com/v1/session     # 426 is right: a browser is not the app
```

A few minutes later `./inupm status` must show the first backup. If it does not: `./inupm logs backup`.

**Building on another computer** is possible if the VPS is too small. In the root of the repository, with `linux/arm64` for an ARM VPS:

```bash
docker build --platform linux/amd64 --build-arg JOBS=4 -f backend/Dockerfile --target server -t inupm-live-server .
docker build --platform linux/amd64 --build-arg JOBS=4 -f backend/Dockerfile --target backup -t inupm-live-backup .
docker save inupm-live-server:latest inupm-live-backup:latest -o inupm.tar
```

Copy `inupm.tar` to the VPS. The first time: `docker load -i inupm.tar`, then `./inupm start`. Later: `./inupm update inupm.tar`. Each job takes up to 1.5 GB of memory. It is slow if the processors differ.

## 6. The app

The app has the address of its server built in, so it is built for your domain.

**By GitHub**, for macOS (Apple silicon), Windows, and Linux at once. In the repository: Actions, "client-release", "Run workflow", then your address, such as `https://chat.example.com`. The files are at the end of the page of the finished run, for people who may see the repository. With [a key for updates](#updates-of-the-app) they also are under "Releases", with longer names and without the outer packing, and there everyone finds them if the repository is public, with the address of your server inside. In a private repository this takes from the free minutes of the account, and a minute of macOS counts as several.

| File | To start it |
| --- | --- |
| `inupm-macos-arm64` | unpack it, also the `inupm.zip` inside, and move `inupm.app` to Applications. Without an [Apple certificate](#without-a-warning-on-macos) macOS says that it cannot check the app for malware: System Settings, Privacy & Security, "Open Anyway" |
| `inupm-windows-x64` | unpack it and open `inupm.exe`. If Windows warns: "More info", "Run anyway" |
| `inupm-linux-x64` | unpack it, then `mkdir -p ~/.local && tar -xzf inupm.tar.gz -C ~/.local`. inupm then stands among the applications. It needs Ubuntu 24.04, Debian 13, or something as new, and [a few libraries](#what-linux-needs) |

Put it where it stays before switching on "Buka saat komputer menyala" in the settings: the computer starts the file from where it was.

### Updates of the app

With a key, every run of "client-release" on the default branch becomes a release, and every app that was built for the same server and with the same key installs it by itself: it looks a minute after the start and every six hours, and the new version takes its place when the app closes. This needs a public repository, because the app has no account at GitHub.

Make the key once, on your own computer:

```bash
openssl genpkey -algorithm ed25519 -out inupm-update.pem
```

If that says that it does not know `ed25519`, which the `openssl` of a Mac may do, `brew install openssl` brings one that does.

1. In the repository, Settings, "Secrets and variables", Actions, add the secret `INUPM_UPDATE_KEY` with everything that is in the file.
2. Keep the file where you keep passwords, and nowhere else. Whoever has it, and may publish releases, decides what runs on the computers of your people. Without it the installed apps take no update any more, and everyone has to install the next one by hand.
3. Run "client-release", and give everyone this first version by hand. An app from before has no key and does not look for updates.

The releases of one repository are for one server, and a run for another one fails at its last step. Its files are still on the page of the run. If your server moves to another domain, delete the old releases first, and have everyone install the app by hand once.

**Update the server first**, then the app, so that no app knows more than its server.

| What can stand in the way | Then |
| --- | --- |
| the app is where its user may not write, such as `Program Files` or `/usr`, or another account of the Mac put it there | it says so and offers the page of the releases |
| macOS, and the app was never moved out of its download | the same |
| macOS without an [Apple certificate](#without-a-warning-on-macos) | macOS takes each version for another app. It may ask for the password of the Keychain, and for microphone, camera, and screen again |

### What Linux needs

Most desktops have all of it. On Ubuntu 24.04 or newer and Debian 13, this installs what may be missing:

```bash
sudo apt install libfontconfig1 libfreetype6 libglib2.0-0t64 libxcb1 libxkbcommon0 libxkbcommon-x11-0 \
  mesa-vulkan-drivers libpulse0 libx11-6 libxcomposite1 libxdamage1 libxext6 libxfixes3 libxrandr2 \
  libdrm2 libgbm1 libpipewire-0.3-0t64 xdg-desktop-portal
```

| For | Needs |
| --- | --- |
| starting at all | fontconfig, freetype, GLib, xcb, and xkbcommon, and a driver for Vulkan or OpenGL |
| sound of calls | `libpulse`, with PulseAudio or PipeWire running |
| sharing a screen, also on Wayland | the libraries of X11, `libdrm`, and `libgbm`. Without one of them the app says that it cannot share |
| sharing a screen on Wayland | also PipeWire, `xdg-desktop-portal`, and the part of it for the desktop: `xdg-desktop-portal-gnome`, `-kde`, or `-wlr` |
| a camera | the right to read `/dev/video*`, which whoever sits at the computer usually has |

### By yourself

On each system that someone uses, with [Rust](https://rustup.rs) 1.100 or newer and a copy of the repository.

On a Mac or on Linux:

```bash
cd client-desktop
INUPM_SERVER=https://chat.example.com cargo build --release
```

On a Mac, `INUPM_SERVER=https://chat.example.com scripts/mac_app.sh --release` makes `target/inupm.app` instead. Only an app like this shows notifications of macOS.

On Windows, in PowerShell:

```powershell
cd client-desktop
$env:INUPM_SERVER = "https://chat.example.com"
$env:AWS_LC_SYS_PREBUILT_NASM = "1"
cargo build --release
```

### Without a warning on macOS

macOS warns of every app from the internet that Apple has not checked, whatever is in it. Nothing in the code of the app changes that. It takes a membership in the [Apple Developer Program](https://developer.apple.com/programs/), which costs money every year. An app that you build on your own Mac opens there without it.

1. As the owner of the membership, make a certificate of the kind "Developer ID Application" at [Certificates](https://developer.apple.com/account/resources/certificates/list). In Keychain Access, export it with its key as a `.p12` file with a password.
2. At [account.apple.com](https://account.apple.com), make an app-specific password. The Team ID is on the [membership page](https://developer.apple.com/account#MembershipDetailsCard).

**By GitHub:** in the repository, Settings, "Secrets and variables", Actions, add these five. "client-release" then signs the app and has Apple check it.

| Secret | Holds |
| --- | --- |
| `APPLE_CERTIFICATE` | what `base64 -i certificate.p12` prints |
| `APPLE_CERTIFICATE_PASSWORD` | the password of the `.p12` file |
| `APPLE_ID` | the email address of the Apple account |
| `APPLE_TEAM_ID` | the Team ID |
| `APPLE_APP_PASSWORD` | the app-specific password |

**By yourself:** with the certificate in the Keychain of the Mac, enter the rest once. It asks for the app-specific password.

```bash
xcrun notarytool store-credentials inupm --apple-id you@example.com --team-id ABCDE12345
```

From then on `scripts/mac_app.sh --release` does the same. The check usually takes a few minutes.

**Only macOS is proven.** Nobody has started the app on Windows or Linux yet, so try it on one computer before you promise it to anyone.

Ubuntu and Debian need these first: `sudo apt install build-essential pkg-config libfontconfig-dev libglib2.0-dev libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev`, and clang 21 or newer. Debian 13 has `clang-22` and Ubuntu 26.04 `clang-21`. Ubuntu 24.04 has neither: `.github/workflows/client-release.yml` shows how to get it from apt.llvm.org. Name it when you build, such as `CC=clang-22 CXX=clang++-22 cargo build --release`. If something is missing, GPUI Kit has [a longer list](https://github.com/longbridge/gpui-kit/blob/main/website/docs/installation.md). Windows needs the "Desktop development with C++" of the Visual Studio Build Tools, which the installer of Rust offers.

The program is then `target/release/inupm`, or `inupm.exe`. It needs no variable any more, and everyone needs one that was built like this. It is not signed, so another computer warns before it opens it the first time.

**Calls are made for macOS, Windows 10 and 11, and Linux, and only macOS is proven with real devices.** What is different elsewhere:

| System | Different |
| --- | --- |
| Windows and Linux | video is encoded by the processor, so a call takes more of it than on a Mac |
| Windows 10 | a yellow frame stands around a shared screen or window. Windows 11 may show it too |
| Windows before 10 version 2004 | sharing a screen ends when any screen is plugged in or out, so that the wrong one is never sent |
| Windows | some changes of a speaker during a call, such as spatial sound, may silence it until another speaker is chosen |
| Windows N | no camera until the Media Feature Pack of Microsoft is installed |
| Linux with X11 | the others do not see the pointer in a shared screen |
| Linux with Wayland | the desktop asks what to share. Cancelling there and a missing portal look the same: nothing happens |
| Linux | cameras are opened directly (V4L2), not through the portal. One that only PipeWire or the portal offers is not listed |

**First sign in.** Enter your address, take the code from the mail, and make a workspace. You own it. Invite others from the settings of the workspace. If no code comes: `./inupm logs server`.

**First call.** Let two people call each other, one of them on another network, such as a phone's: only that shows that the firewall lets calls in. The app must be open to ring. A network that lets out nothing but web pages (TCP 443) cannot take part in calls; everything else works there.

### Keep the server to yourself

Anyone who knows the domain can sign in and make a workspace on your VPS. Once your own workspace is there, write this line into `.env`, and then `./inupm start`:

```bash
INUPM_NEW_WORKSPACES=owners
```

From then on only who owns a workspace makes another one. Everybody else needs an invitation or a link. Strangers can still sign in, but find nothing there.

## 7. Try a restore, before you need one

A backup that was never restored is a hope. Do this once now, and once or twice a year:

```bash
./inupm backup
./inupm restore          # asks first. Everyone is offline for some minutes
```

Look into the app: messages, tasks, a file. Then either

```bash
./inupm restore undo     # back to the data from before
./inupm restore done     # keep the restored one, and free the disk
```

What was written after the backup is not in it, and whoever was removed or signed out since then is back. `undo` loses what was written after the restore. Do it at a quiet hour and choose `undo` if anyone wrote meanwhile.

## 8. Every month

`./inupm status` shows what runs, the last good backup, and the free disk. If a daily backup fails, a mail goes to `INUPM_ADMIN_MAIL`. No mail can come if the whole VPS is gone or mail itself does not work, so look now and then.

Kept are the backups of the last 7 days, 4 weeks, and 6 months. `./inupm backups` lists them.

## 9. Update

```bash
cd ~/inupm && git pull && cd backend/deploy
./inupm update
```

It builds first, while everyone goes on working. Then it makes a backup, and starts the new version: the apps are offline for some seconds, keep what people write, and send it by themselves. If anything fails before the start, the old version just goes on.

If the new version does not work:

```bash
./inupm back
```

If the update did not change the database, nothing is lost. Otherwise `back` says so and asks, because it then needs the backup from right before the update. `./inupm restore undo` takes even that back, and `./inupm restore done` ends it.

Old images and leftovers of builds take room. When no update is in doubt any more: `docker image prune` and `docker builder prune`. The next build is slow again after the second one. **Never** use `docker volume prune` or `docker compose down -v`: that deletes the data.

An update does not end calls that run: nobody can start or join one for some seconds, or come back whose connection broke just then. Only a new version of the media server cuts them off, for some seconds as well.

**From a version without planned meetings:** give everyone a new app (step 6). An older one goes on working, and does not show them.

**From a version without calls:** `./inupm update` adds the key for them to `.env` by itself. Open UDP 7882 and TCP 7881 in the firewall (step 2.3), look at the size of the VPS (step 1), and give everyone a new app (step 6).

PostgreSQL, Caddy, LiveKit, restic, and the system inside the images are pinned to exact versions, so their repairs arrive with updates of this repository.

## 10. Another VPS, or a lost one

1. If the old one still runs: `./inupm backup`, then `./inupm stop`, and do not start it again. Two servers must never back up to the same place.
2. Step 2 on the new one, and `git clone` as in step 4. Then **the old `.env`** in place of `./inupm init`: `nano .env`, paste your copy, and `chmod 600 .env`. If you use SFTP, make the key as in step 4 again: `mkdir ssh` first.
3. `./inupm restore` in place of `./inupm start`. It builds first.
4. Change the A record. Caddy asks for the certificate again and again, with longer and longer pauses. Once `getent` of step 3 shows the new address, `docker compose restart caddy` makes it ask at once, and `./inupm start` leads calls to the new address.
5. `./inupm status`, and look into the app. Then stop paying for the old one, not before.

If you did start with a new `.env` by mistake, nothing is lost, because its backups are refused at the old place: put the old one there and run `./inupm restore`. Only the password of the database must then stay the one of the new `.env`, because the database was made with it.

People stay signed in. The apps notice by themselves that the data is another one, load it again, and send what they had not sent yet.

## When something is wrong

`./inupm status` first, then `./inupm logs`, or with `server`, `caddy`, `database`, `backup`, or `livekit` (calls) behind it.

| What you see | What to do |
| --- | --- |
| `required variable ... is missing a value` | Fill in that line of `.env` |
| `... makes no sense`, `is no number`, `is no time ...`, `holds a $` | That line of `.env` has a wrong form. The file shows the right one. Until then the server goes on with the old one. Then `./inupm start` |
| `port is already allocated`, `address already in use` | Another web server runs on the VPS. `sudo ss -ltnp` shows which. Remove it |
| no certificate, or the browser warns | The A record is wrong or new, an AAAA record exists, or port 80 or 443 is closed in the firewall. Caddy tries again by itself |
| `CALLS DO NOT WORK` at the start | The line above says why. `No address was found`: the A record of step 3 is missing. A port in use: `sudo ss -lntup` shows by what. Then `./inupm start` |
| a call connects to nobody, or ends after some seconds | UDP 7882 and TCP 7881 are closed in the firewall of the company (step 2.3), or the address is wrong: `docker compose exec livekit printenv NODE_IP` must show the public address of the VPS. After a change of the A record: `./inupm start`. If the domain leads somewhere else on purpose, write the address into `INUPM_MEDIA_ADDRESS` |
| calls work for some and not for others | Their network blocks both ports. Another network, such as that of a phone, shows it |
| calls stutter for everyone | `docker stats` during the call: `livekit` near 100 % for each processor, or the network of the VPS is full. Fewer cameras, or a larger VPS: step 1 |
| no mail arrives | `./inupm logs server`. "it was refused": wrong user, password, or sender. "cannot be reached": wrong host, or the company of the VPS blocks mail. Try port 587, or ask them |
| the build was killed | Too little memory: step 2.5, or build on another computer |
| `password authentication failed` for the database | `INUPM_DB_PASSWORD` was changed later. Put the old one back |
| `a newer version of inupm changed this database` | An older version was started after an update. Get the newer one, or `./inupm back` |
| `NO BACKUP`, `RESTIC_PASSWORD is not the password` | It must be the one that the place was first used with |
| `was made by another installation, so nothing was stored` | Two servers use one place. If this one takes over from the other: step 10. Otherwise give it another folder in `RESTIC_REPOSITORY` |
| a mail that the stored backups `may be DAMAGED` | `./inupm check-backup` looks again. If it says the same, set a new, empty place in `RESTIC_REPOSITORY` and run `./inupm start`, so that a good backup exists today. Keep the old place: parts of it may still be readable |
| `parts are GONE from this VPS` | Pieces of uploaded files are missing on the disk, by a damage or by hand. All else works. An older backup may have them, but `./inupm restore ID` takes everything back to that time. `./inupm restore undo` leads forward again |
| `the very first start of the database was cut off`, or at the very first start `the database does not start`, or it lets nobody in though `.env` never changed | **Only if the server never ran here before**, because this deletes the database: `docker compose rm -sf database`, `docker volume rm inupm-live_database`, `./inupm start` |
| `the disk is too full`, `INUPM_FILES cannot be written to` | `df -h`, then the pruning in step 9. Otherwise a larger disk. Then `./inupm start` |
| `the data from before a restore is still here` | You did not decide yet: `./inupm restore done` or `./inupm restore undo`, step 7 |
| a restore or an update was cut off | `./inupm start`. It goes on, or starts with the data as it was |
| the apps say they are offline | `./inupm status`. If all is healthy, look at the domain and the certificate with the `curl` of step 5 |
