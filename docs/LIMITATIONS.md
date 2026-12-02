# Limitations

What xrs can't do yet, what X doesn't allow, and where xrs deliberately looks or
behaves differently from x.com.

## Not possible, because of X

- **Editing posts** needs X Premium. xrs offers Edit on your own editable posts
  when your account has Premium; without it X refuses the save.
- **Location on posts** only works after you turn on *Add location information
  to your posts* in X's privacy settings. xrs links you to that page.
- **Bookmark folders** are only available to accounts X allows. Other accounts
  see no folder row, as on x.com.
- **Withdrawing a request to join a community** isn't offered by X anywhere.
- **Rating Community Notes** needs a Community Notes contributor account.
- **Instant updates:** new posts and notifications arrive when xrs checks for
  them. x.com doesn't have a live connection for these either.
- **Affiliates and Articles tabs** on profiles: no usable data source was found.

## Not built

- More than the first page of GIF search results.
- Captions and custom thumbnails for uploaded videos.
- Drafts with attachments sync to X; xrs keeps those locally instead.
- Spaces audio and the Top articles shortcut.

## Shown in the web window instead

Messages (X's chat is end-to-end encrypted), Grok, Spaces, Premium, reporting
and X's account settings open x.com's own pages in a separate WebView2 window.
On pages xrs draws itself, that window offers *Open in xrs*.

## Differences from x.com

- **Font:** Segoe UI instead of x.com's Chirp, so text can sit a pixel or two
  differently.
- **Headers** are translucent but not blurred.
- **Startup:** a dark frame can show briefly before the first paint.
- **Dim theme:** x.com's website dropped it; xrs uses the Dim colours from X's
  phone apps.
- **Video player:** no playback speed, picture-in-picture or caption settings.
- **Embed sheet:** the code can be copied, but the preview options do nothing.
- **Translate bio** is shown when X says a bio can be translated, though x.com
  no longer shows the link.
- **Narrow windows** keep the left rail, as x.com does on desktop; the phone
  layout is only used for testing (`XRS_PHONE=1`).
- **Promo cards** don't animate.
- **Print** in the web window opens print preview on newer WebView2 versions
  only.

## Not yet checked by hand

These are built and covered by tests, but haven't been exercised on a real
setup:

- moving the window between monitors with different scaling;
- the window's system menu, the taskbar unread dot and a full Narrator pass;
- clicking a real Windows notification;
- switching between two signed-in accounts;
- changing the send time of a scheduled post, and syncing text drafts with X.
