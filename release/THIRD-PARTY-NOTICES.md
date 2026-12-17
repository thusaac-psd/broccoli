# Third-party software in a Broccoli release

Broccoli is under the MIT licence (`LICENSE`). A release also hands out programs
other projects wrote, unchanged, under their own licences. Each is listed here
with where its licence and its source are. Broccoli runs each as a separate
program and links none of them.

## ffmpeg

The server serves a static ffmpeg at `/downloads/ffmpeg`, which the studio
capture agent installs on contestant machines to send their screen and webcam.
It is FFmpeg built by BtbN/FFmpeg-Builds (release `autobuild-2026-11-30-12-45`,
the `gpl` variant). It includes GNU GPL libraries such as libx264, so it is
under the GNU GPL. The full text of that licence, as the build ships it, is
`FFMPEG-LICENSE.txt` beside this file in the release bundle, and the server
serves it at `/downloads/ffmpeg/LICENSE.txt`.

Its complete corresponding source is FFmpeg at commit `945159fc5b`
(<https://git.ffmpeg.org/ffmpeg.git>) and the build scripts at tag
`autobuild-2026-11-30-12-45` of <https://github.com/BtbN/FFmpeg-Builds>, which
name and build every library it includes. Each copy the agent installs has its
licence (`FFMPEG-LICENSE.txt`) and the same notice (`FFMPEG-NOTICE.txt`) beside
it.

## isolate

The worker images run submissions in isolate, built from
<https://github.com/ioi/isolate> at tag `v2.0` and installed unchanged. It is
under the GNU GPL (the `COPYING` file in its source). Its source is that tag.

## Compilers, runtimes and system packages

The worker images hold the compilers and runtimes that judging uses, such as
gcc, g++, Python and Java, and the base system. Each is its distribution's
package, unchanged. A package's licence is in
`/usr/share/doc/<package>/copyright` inside the image. The source of every
version of a package is in the distribution's archive:
<https://snapshot.debian.org> for Debian and <https://launchpad.net/ubuntu> for
Ubuntu.

## MediaMTX

The studio media relay runs MediaMTX, shipped in `tools/studio/` with its MIT
licence (`MEDIAMTX-LICENSE`). Its source is
<https://github.com/bluenviron/mediamtx>.

## Infrastructure images

The bundle's `images/` directory holds these images unchanged, as their projects
publish them on Docker Hub. Each runs as its own container. The licence of the
program is in the project named, and the Alpine Linux base packages of each
image (such as BusyBox, under the GNU GPL) have theirs in `/usr/share/licenses`
or the package's source at <https://gitlab.alpinelinux.org/alpine/aports>.

| Image                      | Program    | Licence                                                        | Source                                   |
| -------------------------- | ---------- | -------------------------------------------------------------- | ---------------------------------------- |
| `postgres:18-alpine`       | PostgreSQL | PostgreSQL Licence                                             | <https://www.postgresql.org/ftp/source/> |
| `redis:7-alpine`           | Redis 7.4  | Redis Source Available Licence 2.0 or SSPL 1.0, at your choice | <https://github.com/redis/redis>         |
| `chrislusf/seaweedfs:4.15` | SeaweedFS  | Apache Licence 2.0                                             | <https://github.com/seaweedfs/seaweedfs> |
| `caddy:2-alpine`           | Caddy      | Apache Licence 2.0                                             | <https://github.com/caddyserver/caddy>   |

Redis 7.4 is source-available, not open source. Both licences let you run it as
this bundle does, as the internal message queue of your own deployment; neither
lets you offer Redis itself to others as a service.

## Getting the source

For three years after a release, anyone may ask the Broccoli project for a copy
of the source of any GPL program above as that release ships it, for no more
than the cost of providing it, by opening an issue at
<https://github.com/thusaac-psd/broccoli/issues>.
