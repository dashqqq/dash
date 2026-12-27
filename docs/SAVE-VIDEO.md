# Save this video

While a page plays an ordinary video, the address bar shows a small button. It opens a list
with the qualities and their sizes. A choice goes into Downloads, like any other file.

## What dash saves

- A video file that the page plays directly. WebView2 downloads it, like every other file.
- Open streams: HLS and MPEG-DASH, with H.264 pictures and AAC sound. dash fetches the
  pieces, up to six at a time, and joins them into one MP4 file. Nothing is encoded again, so
  every picture and every bit of sound stays as it was.

## What dash does not save

| What | What happens |
|---|---|
| Copy-protected video (Widevine, PlayReady, FairPlay) | "This video is protected against copying" |
| Encrypted streams, also with a key that anybody can fetch | The same. dash never asks for the key |
| Live broadcasts | "If the site keeps it, save it when it is over" |
| Other formats (H.265, AV1, VP9, Opus, AC-3) | "cannot put into one file" |
| Streams with several parts of different kinds, such as inserted advertisements | The same |
| Videos in a frame of another site | No button. dash looks only at the page itself |
| Sites on the list below | No button |

## Sites without the button

Their terms do not allow saving, as far as dash's makers know. **The list comes from general
knowledge. It is not legal advice, and it is surely not complete.** Everything below these
names counts as well, and so do videos that another page fetches from there.

- Google: youtube.com, youtu.be, youtube-nocookie.com, youtubekids.com, googlevideo.com
- Films and series: netflix.com, nflxvideo.net, primevideo.com, aiv-cdn.net, every Amazon
  shop, disneyplus.com, hotstar.com, jiohotstar.com, hulu.com, max.com, hbomax.com,
  peacocktv.com, paramountplus.com, tv.apple.com, crunchyroll.com, sonyliv.com, zee5.com,
  mubi.com, bbc.co.uk
- Music: spotify.com, soundcloud.com
- Live: twitch.tv, ttvnw.net, kick.com
- Social: tiktok.com, tiktokcdn.com, instagram.com, cdninstagram.com, facebook.com,
  fbcdn.net, threads.net, x.com, twitter.com, twimg.com, snapchat.com, linkedin.com,
  licdn.com, pinterest.com, pinimg.com, reddit.com, redd.it
- Video: vimeo.com, vimeocdn.com, dailymotion.com, dmcdn.net, bilibili.com
- Courses: udemy.com, coursera.org, skillshare.com, masterclass.com

The list is `NOT_HERE` in `crates/ui/src/browser_window/films.rs`.

The first time, the list also says: "Save only videos that you are allowed to save."

## How it is safe

- **The page cannot send dash into the user's own network.** What a page on the internet
  lists may only lead to the internet. Every address is checked, also after a redirect. The
  names are looked up for this check, and again for the connection. A server that changes its
  answer in between could make dash ask a device at home for something. It would get nothing
  back, and dash only ever reads.
- **Cookies** are those that the browser itself would send there. They stay in memory.
- **The parts that read lists and pieces** are dash's own, without unsafe code. Everything has
  a limit: the size of lists and pieces, their number, redirects, and memory.
- **Joining uses only the media tools of Windows**, in a separate process. It may write into
  one empty folder and nowhere else, start no program, and use 1 GB. It can still read files
  of the user and reach the network, like any program: a full sandbox is a possible next step.
  dash takes only a real file from it, never a link.
- The file gets the mark "from the internet", and Windows scans it.
- A private window leaves only the file.

## Going on after a break

Every two seconds dash writes down which pieces are complete, first the bytes and then the
note. After a pause, a lost connection, a crash or a power cut it goes on from there. If the
site has put another version online, dash says so and does not mix the two.

## Tested

- `bench films`: four kinds of streams and a direct file, compared picture by picture with the
  original. Protected, live and missing ones. Pieces that are gone, damaged, late or cut off.
  Pausing, cancelling, forced stops, and a private window.
- `DASH_FILMS=public bench films`: five streams that Apple, Mux, Akamai and Envivio publish
  for testing players. On 25 December 2026 all five were complete, up to 30 minutes long.
- `cargo test -p video`: what the joining process can do if a film has taken it over.

Not tested: the edition of Windows without media tools (N), and sites that need a sign-in.
