# Test pages

Local pages for Jalousie's VM tests (`tests/vm/jalousie-*.ini`), put on the
`test-web` data disk by `tests/vm/make-test-images.sh`; in the VM they are
in `/data/web`. Nothing here loads anything from the internet.

| Page | For |
|---|---|
| `red.html`, `blue.html`, `green.html` | A page in one colour, for `pixel` checks |
| `text.html` | Words to find, a download link, a link that opens a tab |
| `spell.html` | A text box with misspelt words |
| `red.pdf` | A one-page PDF in red, for the PDF viewer |
| `opener.html`, `closer.html` | A page's own pop-up window, which closes itself |
| `dialogs.html` | A JavaScript alert, a file chooser and printing |
| `upload.txt` | The file the file chooser picks |
| `ticker.html` | A page counting seconds in its title (is it frozen?) |
| `tone.html`, `tone.wav` | A page that plays a tone once clicked (playing pages aren't frozen) |
| `hog.html` | A page that keeps 120 MB in memory (for memory pressure) |
| `article.html`, `harbour.png` | A news article with a masthead and menu, an ad, sharing links, related stories, comments, a sidebar and a footer (each piece of clutter has the word CLUTTER), for reader mode (`jalousie-reader`) |
| `noarticle.html` | A page with no article (a control panel's buttons), for reader mode's note |
| `cookie-server.py` | A small site run on the test host (`jalousie-sessions`, at 10.0.2.2:8077): gives a cookie and logs which requests carried one |
| `site-server.py` | Small sites with cookies, run on the test host (`jalousie-cookies`, at 10.0.2.2:8079, every host name mapped to it): a cookie, a page that shows whether it came back, a framed site, a sign-in form, a consent box in OneTrust's markup; a page with a web app manifest and icon (`jalousie-apps`); a Windows program to download; sign-in and sign-up forms for the password vault (`jalousie-vault`); `tests/flatpak/make-repo.sh` for `flatpak`; also for `bottle-links` |
| `shield-server.py` | A small news site with ads and trackers, run on the test host (`jalousie-shield`, at 10.0.2.2:8078, every host name mapped to it): logs each request's host, path, query and `Sec-GPC` header |
| `media-server.py`, `media.html` | The camera and microphone test site (`jalousie-media`), run on the test host at 10.0.2.2:8080 (http) and 8443 (https, with a certificate it makes for the `.test` names): `media.html` asks for the camera and microphone (its query says what) and puts the result in its title (live tracks, device names, whether the picture is black, the loudest microphone sample); `/frame.html` puts it in a frame from another site; `/ticker.html` counts seconds |
