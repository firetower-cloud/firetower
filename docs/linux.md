# Firetower on Linux

**The Linux download is no longer built.** The last one,
`Firetower_0.52.0_amd64.AppImage`, is still on the
[releases page](https://github.com/firetower-cloud/firetower/releases) and
still runs. Nothing newer is coming, and it will not update itself. Firetower
in a browser is the same application.

The rest of this page is about the copy you already have.

The AppImage carries its own GTK and WebKit, so it runs on any reasonably
current distribution without installing anything. It is the same application
the Mac and Windows builds are: the same window, the same servers, and your
sign-ins kept in the system keyring wherever there is one to keep them in. On
a machine with no Secret Service running, Firetower says so and asks for your
password again rather than pretending to have remembered it.

It is **x86_64 only**: Intel and AMD. There is no ARM build, so a Raspberry Pi
or an ARM laptop cannot run it.

## Running it

```sh
chmod +x Firetower_*_amd64.AppImage
./Firetower_*_amd64.AppImage
```

Put it anywhere you like. `~/Applications` and `~/bin` are both fine.

## It no longer updates itself

Firetower still looks for a newer version after start and every ten minutes
after that. There is nothing newer to find, so it offers nothing and the file
you launched is never replaced.

While updates were published, Firetower downloaded the new release and wrote
it over the AppImage you launched, every update signed and the signature
checked first. That is why the file had to be somewhere you could write to,
and it is why that no longer matters.

## What does not work

Linux was tagged **Experimental**, and this is what that meant in practice.
None of it stops the application working; all of it is known, and none of it
is a bug worth reporting.

* **No tray icon.** Firetower does not appear in a system tray or indicator
  area. Nothing in the application points at one, so there is no gap where
  something should be — closing the window closes the application.
* **No badge on the dock or taskbar.** The count of things waiting for you is
  in the window — on the rail, and on each panel — but not on the launcher
  icon. It needs a running Unity session, which nothing ships any more.
* **No poster images on artifacts.** The desk builds photograph an artifact so
  the list shows what each one looks like. That is macOS and Windows only, so
  here the artifacts are a list with their names and nothing to look at until
  you open one.
* **The top corners of the window do not resize diagonally.** The window has
  no system title bar — Firetower draws its own — and the top five pixels are
  the toolkit's, which treats the whole of that edge as *top*. Drag a bottom
  corner to resize both directions at once, or the top edge and a side in
  turn. Every other edge and both bottom corners behave normally.
* **WebKit's subprocess sandbox is off**, as it is in every stock Tauri
  application on Linux. Turning it on needs a hook the framework does not
  offer before the window is created, and the alternative — forcing it with an
  environment variable — leaves the application with no window at all on any
  machine where unprivileged user namespaces are disabled. We would rather
  ship something that runs. The web view still enforces the content-security
  policy, and the application talks only to the servers you connect it to.

## The `.deb` that is not here

Earlier builds were published as a `.deb` as well, and were installed that
way by the people who tried them. The release carries only the AppImage.

A `.deb` cannot update itself: the only way to replace one in place is
`dpkg -i` as root, which an application cannot ask for in the middle of an
update. So a released `.deb` would be a copy of Firetower that quietly stayed
where it was while every other platform moved — and a download that cannot
keep itself current is worse than one more step at installation time.

A `.deb` was always meant to come back once there was an apt repository to
serve it from, which is what makes `apt upgrade` the update mechanism and the
right one on a machine that already has a package manager. Nothing is being
built now, so that is where it stands.

## If something is wrong

Open an issue with the distribution, its version, and whether you are on
Wayland or X11 (`echo $XDG_SESSION_TYPE`). Running it from a terminal and
pasting what it printed is worth more than a description of the window: the
failures that are particular to this build are nearly all in the first few
lines of output, and the window may show nothing at all when one of them
happens.
