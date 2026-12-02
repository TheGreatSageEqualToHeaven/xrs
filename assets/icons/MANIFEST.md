# X icon assets converted from APK vector drawables

Source: the X Android app's res/drawable/ (X 12.46.1-prod.01, resource-only APK decode). Every SVG reuses the original android:pathData verbatim: viewBox equals the Android viewport; no paths were redrawn. Neutral single-color icons use fill="currentColor" (original color is recorded in each SVG header comment and in the table). Multi-tone and branded colors are preserved literally. fillType="evenOdd" becomes fill-rule="evenodd"; group transforms and clip paths are preserved.

Colour policy: single neutral color means tintable (currentColor); #00000000 means fill="none"; multiple neutral colors (e.g. Grok shortcut) or any saturated color means literal colors; @drawable/$... gradient references are resolved to SVG linearGradient from the referenced Android gradient XML.

## Navigation

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| nav-home-filled.svg | Home (filled) | res/drawable/ic_vector_home.xml | #000000 | Bottom/left nav Home, active state; neutral fill/stroke mapped to currentColor |
| nav-home-outline.svg | Home (outline) | res/drawable/ic_vector_home_stroke.xml | #000000 | Bottom/left nav Home, inactive state; neutral fill/stroke mapped to currentColor |
| nav-search-filled.svg | Explore / Search (filled) | res/drawable/ic_vector_search.xml | #000000 | evenOdd fill rule; Explore tab, active state; neutral fill/stroke mapped to currentColor |
| nav-search-outline.svg | Explore / Search (outline) | res/drawable/ic_vector_search_stroke.xml | #000000 | evenOdd fill rule; Explore tab, inactive state; search fields; neutral fill/stroke mapped to currentColor |
| nav-search-no-margin.svg | Search (tight viewport) | res/drawable/ic_vector_search_nomargin.xml | #000000 | Search icon with zero surrounding padding; neutral fill/stroke mapped to currentColor |
| nav-communities-filled.svg | Communities (filled) | res/drawable/ic_vector_communities.xml | #000000 | Communities tab, active state; neutral fill/stroke mapped to currentColor |
| nav-communities-outline.svg | Communities (outline) | res/drawable/ic_vector_communities_stroke.xml | #000000 | evenOdd fill rule; Communities tab, inactive state; neutral fill/stroke mapped to currentColor |
| nav-communities-add-outline.svg | Create Community | res/drawable/ic_vector_communities_plus_stroke.xml | #000000 | evenOdd fill rule; Plus badge on Communities; neutral fill/stroke mapped to currentColor |
| nav-notifications-filled.svg | Notifications (filled) | res/drawable/ic_vector_notifications.xml | #000000 | Notifications tab, active state; neutral fill/stroke mapped to currentColor |
| nav-notifications-outline.svg | Notifications (outline) | res/drawable/ic_vector_notifications_stroke.xml | #000000 | Notifications tab, inactive state; neutral fill/stroke mapped to currentColor |
| nav-notification-bell-dot.svg | Notification bell with unread dot | res/drawable/ic_vector_notification_bell_dot.xml | #00000000, #ffffff | stroke paths; Unread indicator variant; neutral fill/stroke mapped to currentColor |
| nav-messages-filled.svg | Messages (filled) | res/drawable/ic_vector_messages.xml | #000000 | Messages / DM tab, active state; neutral fill/stroke mapped to currentColor |
| nav-messages-outline.svg | Messages (outline) | res/drawable/ic_vector_messages_stroke.xml | #000000 | Messages / DM tab, inactive state; neutral fill/stroke mapped to currentColor |
| nav-grok.svg | Grok mark | res/drawable/ic_vector_grok_icon.xml | #000000 | clip-path preserved as SVG clipPath; Grok tab / assistant entry point; neutral fill/stroke mapped to currentColor |
| nav-grok-filled.svg | Grok mark (solid) | res/drawable/ic_vector_grok_icon_filled.xml | #ff000000 | Solid Grok tab variant; neutral fill/stroke mapped to currentColor |
| nav-grok-outline.svg | Grok mark (outline) | res/drawable/ic_vector_grok_stroke.xml | #000000 | evenOdd fill rule; Outlined Grok tab variant; neutral fill/stroke mapped to currentColor |
| nav-grok-create.svg | Grok create | res/drawable/ic_vector_grok_create.xml | #000 | stroke paths; Create-with-Grok affordance; stroke-only paths; neutral fill/stroke mapped to currentColor |
| nav-grok-shortcut.svg | Grok app shortcut | res/drawable/ic_vector_grok_shortcut.xml | #000, #fff | clip-path preserved as SVG clipPath; 56dp shortcut icon; two-tone black/white; two-tone artwork: original colors preserved |
| nav-grok-logo.svg | Grok logo (white) | res/drawable/ic_vector_grok_logo.xml | #ffffff | Grok branding on dark surfaces; neutral fill/stroke mapped to currentColor |
| nav-grok-wordmark.svg | Grok wordmark | res/drawable/ic_vector_grok_text.xml | #000 | clip-path preserved as SVG clipPath; Grok text lockup; neutral fill/stroke mapped to currentColor |
| nav-grok-tab.svg | Grok tab with label | res/drawable/ic_vector_xai_grok_tab.xml | #000000 | evenOdd fill rule; 32dp tab icon containing Grok mark and wordmark; neutral fill/stroke mapped to currentColor |
| nav-grok-tab-outline.svg | Grok tab with label (outline) | res/drawable/ic_vector_xai_grok_tab_stroke.xml | #000000 | evenOdd fill rule; Outlined 32dp tab variant; neutral fill/stroke mapped to currentColor |
| nav-bookmarks-filled.svg | Bookmarks (filled) | res/drawable/ic_vector_bookmark.xml | #000000 | Bookmarks tab; also post action row; neutral fill/stroke mapped to currentColor |
| nav-bookmarks-outline.svg | Bookmarks (outline) | res/drawable/ic_vector_bookmark_stroke.xml | #000000 | Bookmarks tab inactive; also post action row; neutral fill/stroke mapped to currentColor |
| nav-bookmark-collections-filled.svg | Bookmark Collections (filled) | res/drawable/ic_vector_bookmark_collections.xml | #ff000000 | Saved collections; neutral fill/stroke mapped to currentColor |
| nav-bookmark-collections-outline.svg | Bookmark Collections (outline) | res/drawable/ic_vector_bookmark_collections_stroke.xml | #000000 | evenOdd fill rule; Saved collections, inactive; neutral fill/stroke mapped to currentColor |
| nav-lists-filled.svg | Lists (filled) | res/drawable/ic_vector_lists.xml | #000000 | evenOdd fill rule; Lists tab, active state; neutral fill/stroke mapped to currentColor |
| nav-lists-outline.svg | Lists (outline) | res/drawable/ic_vector_lists_stroke.xml | #000000 | evenOdd fill rule; Lists tab, inactive state; neutral fill/stroke mapped to currentColor |
| nav-profile-filled.svg | Profile (filled) | res/drawable/ic_vector_person.xml | #000000 | Profile tab, active state; neutral fill/stroke mapped to currentColor |
| nav-profile-outline.svg | Profile (outline) | res/drawable/ic_vector_person_stroke.xml | #000000 | evenOdd fill rule; Profile tab, inactive state; neutral fill/stroke mapped to currentColor |
| nav-account.svg | Account / profile | res/drawable/ic_vector_account.xml | #000000 | evenOdd fill rule; Alternate account glyph; neutral fill/stroke mapped to currentColor |
| nav-more-horizontal.svg | More (three dots) | res/drawable/ic_vector_more.xml | #000000 | Overflow tab and post overflow; neutral fill/stroke mapped to currentColor |
| nav-more-circle.svg | More in circle | res/drawable/ic_vector_more_circle.xml | #000000 | evenOdd fill rule; Circular overflow button; neutral fill/stroke mapped to currentColor |
| nav-overflow.svg | Overflow (solid dots) | res/drawable/ic_vector_overflow.xml | #ff000000 | Solid overflow glyph; neutral fill/stroke mapped to currentColor |
| nav-settings-filled.svg | Settings (filled) | res/drawable/ic_vector_settings.xml | #000000 | evenOdd fill rule; Settings gear; neutral fill/stroke mapped to currentColor |
| nav-settings-outline.svg | Settings (outline) | res/drawable/ic_vector_settings_stroke.xml | #000000 | evenOdd fill rule; Settings gear, outlined; neutral fill/stroke mapped to currentColor |
| nav-settings-sliders.svg | Settings sliders | res/drawable/ic_vector_settings_slider.xml | #000000 | evenOdd fill rule; Filter / preferences; neutral fill/stroke mapped to currentColor |
| nav-compose-filled.svg | Compose (filled) | res/drawable/ic_vector_compose.xml | #000000 | evenOdd fill rule; Floating compose button; neutral fill/stroke mapped to currentColor |
| nav-compose-dm.svg | New direct message | res/drawable/ic_vector_compose_dm.xml | #000000 | evenOdd fill rule; Compose DM shortcut; neutral fill/stroke mapped to currentColor |
| nav-compose-write.svg | Write / post | res/drawable/ic_vector_write.xml | #ff000000 | Alternate compose glyph; neutral fill/stroke mapped to currentColor |
| nav-compose-feather.svg | Feather (compose) | res/drawable/ic_vector_feather.xml | #000000 | Legacy compose metaphor; neutral fill/stroke mapped to currentColor |
| nav-compose-quill.svg | Quill (compose) | res/drawable/ic_vector_quill.xml | #000000 | evenOdd fill rule; Alternate compose glyph; neutral fill/stroke mapped to currentColor |

## Post actions

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| action-reply-filled.svg | Reply (filled) | res/drawable/ic_vector_reply.xml | #000000 | evenOdd fill rule; Post action row, active state; neutral fill/stroke mapped to currentColor |
| action-reply-outline.svg | Reply (outline) | res/drawable/ic_vector_reply_stroke.xml | #000000 | Post action row, default state; neutral fill/stroke mapped to currentColor |
| action-reply-outline-bold.svg | Reply (bold outline) | res/drawable/ic_vector_reply_stroke_bold.xml | #000000 | High-emphasis reply; neutral fill/stroke mapped to currentColor |
| action-reply-alt-filled.svg | Reply alternate (filled) | res/drawable/ic_vector_reply_alt.xml | #000000 | Alternate reply glyph; neutral fill/stroke mapped to currentColor |
| action-reply-alt-outline.svg | Reply alternate (outline) | res/drawable/ic_vector_reply_alt_stroke.xml | #000000 | Alternate reply glyph; neutral fill/stroke mapped to currentColor |
| action-reply-round-outline.svg | Reply in circle | res/drawable/ic_vector_reply_round_stroke.xml | #000000 | Round reply button; neutral fill/stroke mapped to currentColor |
| action-reply-arrow.svg | Reply arrow | res/drawable/ic_vector_reply_arrow.xml | #00000000, #ffffff | stroke paths; Inline reply affordance; neutral fill/stroke mapped to currentColor |
| action-repost-filled.svg | Repost (filled) | res/drawable/ic_vector_retweet.xml | #000000 | Repost action, active state; neutral fill/stroke mapped to currentColor |
| action-repost-outline.svg | Repost (outline) | res/drawable/ic_vector_retweet_stroke.xml | #000000 | Repost action, default state; neutral fill/stroke mapped to currentColor |
| action-repost-bold.svg | Repost (bold) | res/drawable/ic_vector_retweet_bold.xml | #000000 | High-emphasis repost; neutral fill/stroke mapped to currentColor |
| action-repost-outline-bold.svg | Repost (bold outline) | res/drawable/ic_vector_retweet_stroke_bold.xml | #000000 | High-emphasis outlined repost; neutral fill/stroke mapped to currentColor |
| action-repost-round-outline.svg | Repost in circle | res/drawable/ic_vector_retweet_round_stroke.xml | #000000 | Round repost button; neutral fill/stroke mapped to currentColor |
| action-like-filled.svg | Like (filled) | res/drawable/ic_vector_heart.xml | #000000 | evenOdd fill rule; Like action, active state; neutral fill/stroke mapped to currentColor |
| action-like-outline.svg | Like (outline) | res/drawable/ic_vector_heart_stroke.xml | #000000 | Like action, default state; neutral fill/stroke mapped to currentColor |
| action-like-bold.svg | Like (bold) | res/drawable/ic_vector_heart_bold.xml | #000000 | evenOdd fill rule; High-emphasis like; neutral fill/stroke mapped to currentColor |
| action-like-outline-bold.svg | Like (bold outline) | res/drawable/ic_vector_heart_stroke_bold.xml | #000000 | High-emphasis outlined like; neutral fill/stroke mapped to currentColor |
| action-like-burst.svg | Like burst | res/drawable/ic_vector_heart_burst.xml | #000000 | Like animation / celebration; neutral fill/stroke mapped to currentColor |
| action-like-plus-filled.svg | Like + (filled) | res/drawable/ic_vector_heart_plus.xml | #000000 | Add reaction; neutral fill/stroke mapped to currentColor |
| action-like-plus-outline.svg | Like + (outline) | res/drawable/ic_vector_heart_plus_stroke.xml | #000000 | evenOdd fill rule; Add reaction, outlined; neutral fill/stroke mapped to currentColor |
| action-like-disabled-outline.svg | Like unavailable | res/drawable/ic_vector_heart_disabled_stroke.xml | #000000 | evenOdd fill rule; Disabled like state; neutral fill/stroke mapped to currentColor |
| action-views-filled.svg | Views / analytics (filled) | res/drawable/ic_vector_bar_chart.xml | #000000 | Post view count glyph; neutral fill/stroke mapped to currentColor |
| action-views-bold.svg | Views / analytics (bold) | res/drawable/ic_vector_bar_chart_bold.xml | #000000 | High-emphasis analytics; neutral fill/stroke mapped to currentColor |
| action-views-horizontal.svg | Views (horizontal bars) | res/drawable/ic_vector_bar_chart_horizontal.xml | #000000 | evenOdd fill rule; Alternate analytics glyph; also used for polls; neutral fill/stroke mapped to currentColor |
| action-views-horizontal-outline.svg | Views (horizontal outline) | res/drawable/ic_vector_bar_chart_horizontal_stroke.xml | #000000 | evenOdd fill rule; Outlined analytics / poll glyph; neutral fill/stroke mapped to currentColor |
| action-views-line.svg | Analytics line chart | res/drawable/ic_vector_chart_line.xml | #000000 | Trend chart; neutral fill/stroke mapped to currentColor |
| action-views-eye.svg | Views (eye) | res/drawable/ic_vector_eye.xml | #000000 | evenOdd fill rule; Impressions / view count alternate; neutral fill/stroke mapped to currentColor |
| action-views-eye-off.svg | Views hidden | res/drawable/ic_vector_eye_off.xml | #000000 | evenOdd fill rule; Hidden impressions; neutral fill/stroke mapped to currentColor |
| action-trending.svg | Trending | res/drawable/ic_vector_trending_stroke.xml | #000000 | Trend indicator; neutral fill/stroke mapped to currentColor |
| action-share-filled.svg | Share (filled) | res/drawable/ic_vector_share.xml | #000000 | Post share action, active state; neutral fill/stroke mapped to currentColor |
| action-share-outline.svg | Share (outline) | res/drawable/ic_vector_share_stroke.xml | #000000 | Post share action, default state; neutral fill/stroke mapped to currentColor |
| action-share-outline-bold.svg | Share (bold outline) | res/drawable/ic_vector_share_stroke_bold.xml | #000000 | High-emphasis share; neutral fill/stroke mapped to currentColor |
| action-share-android.svg | Share (Android) | res/drawable/ic_vector_share_android.xml | #ff000000 | System share sheet; neutral fill/stroke mapped to currentColor |
| action-quickshare-filled.svg | Quick Share (filled) | res/drawable/ic_vector_quickshare.xml | #000000 | Nearby share; neutral fill/stroke mapped to currentColor |
| action-quickshare-outline.svg | Quick Share (outline) | res/drawable/ic_vector_quickshare_stroke.xml | #000000 | evenOdd fill rule; Nearby share, outlined; neutral fill/stroke mapped to currentColor |
| action-post-more.svg | Post overflow | res/drawable/ic_vector_post_more.xml | #000000 | Three-dot menu on a post; neutral fill/stroke mapped to currentColor |
| action-quote.svg | Quote post | res/drawable/ic_vector_quote_stroke.xml | #000000 | evenOdd fill rule; Quote / retweet-with-comment; neutral fill/stroke mapped to currentColor |
| action-send-outline.svg | Send (outline) | res/drawable/ic_vector_send.xml | #00000000, #ff000000 | stroke paths; Send / reply submit; neutral fill/stroke mapped to currentColor |
| action-send-stroke-outline.svg | Send (stroke) | res/drawable/ic_vector_send_stroke.xml | #000000 | Alternate send glyph; neutral fill/stroke mapped to currentColor |
| action-pin-filled.svg | Pin (filled) | res/drawable/ic_vector_pin.xml | #000000 | Pin post to profile; neutral fill/stroke mapped to currentColor |
| action-pin-outline.svg | Pin (outline) | res/drawable/ic_vector_pin_stroke.xml | #000000 | evenOdd fill rule; Pin post, outlined; neutral fill/stroke mapped to currentColor |
| action-follow-filled.svg | Follow (filled) | res/drawable/ic_vector_follow.xml | #000000 | evenOdd fill rule; Follow button, active; neutral fill/stroke mapped to currentColor |
| action-following.svg | Following | res/drawable/ic_vector_following.xml | #000000 | Already-following state; neutral fill/stroke mapped to currentColor |
| action-follow-plus.svg | Follow + | res/drawable/ic_vector_follow_plus.xml | #000000 | Add follow; neutral fill/stroke mapped to currentColor |
| action-superfollow-filled.svg | Superfollow (filled) | res/drawable/ic_vector_superfollow.xml | #000000 | Subscription / Premium follow; neutral fill/stroke mapped to currentColor |
| action-superfollow-outline.svg | Superfollow (outline) | res/drawable/ic_vector_superfollow_stroke.xml | #000000 | evenOdd fill rule; Subscription follow, outlined; neutral fill/stroke mapped to currentColor |
| action-bookmark-add.svg | Add bookmark | res/drawable/ic_vector_bookmark_plus_stroke.xml | #000000 | Bookmark with plus; neutral fill/stroke mapped to currentColor |
| action-bookmark-remove.svg | Remove bookmark | res/drawable/ic_vector_bookmark_close_stroke.xml | #000000 | Bookmark with close; neutral fill/stroke mapped to currentColor |

## Composer

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| compose-photo-filled.svg | Photo (filled) | res/drawable/ic_vector_photo.xml | #000000 | evenOdd fill rule; Attach image; neutral fill/stroke mapped to currentColor |
| compose-photo-outline.svg | Photo (outline) | res/drawable/ic_vector_photo_stroke.xml | #000000 | evenOdd fill rule; Attach image, outlined; neutral fill/stroke mapped to currentColor |
| compose-image-collection.svg | Image collection | res/drawable/ic_vector_image_collection.xml | #ff000000, #00000000 | evenOdd fill rule; stroke paths; Multi-image picker; neutral fill/stroke mapped to currentColor |
| compose-image-edit.svg | Edit image | res/drawable/ic_vector_image_edit.xml | #ffffff | evenOdd fill rule; Crop / edit attachment; neutral fill/stroke mapped to currentColor |
| compose-camera-filled.svg | Camera (filled) | res/drawable/ic_vector_camera.xml | #000000 | evenOdd fill rule; Take photo; neutral fill/stroke mapped to currentColor |
| compose-camera-outline.svg | Camera (outline) | res/drawable/ic_vector_camera_stroke.xml | #000000 | evenOdd fill rule; Take photo, outlined; neutral fill/stroke mapped to currentColor |
| compose-camera-plus.svg | CameraPlus | res/drawable/ic_vector_camera_plus.xml | #000000 | Edit-profile banner/avatar “add photo” control; neutral fill mapped to currentColor |
| misc-image-edit.svg | ImageEdit | res/drawable/ic_vector_image_edit.xml | #ffffff | Edit-profile banner “edit photo” control (x-web's second overlay button); neutral fill mapped to currentColor |
| compose-gif-filled.svg | GIF (filled) | res/drawable/ic_vector_gif.xml | #ff000000 | GIF picker; neutral fill/stroke mapped to currentColor |
| compose-gif.svg | GIF composer button | res/drawable/ic_vector_gif_compose.xml | #000000 | GIF button in composer; neutral fill/stroke mapped to currentColor |
| compose-gif-off.svg | GIF disabled | res/drawable/ic_vector_gif_compose_off.xml | #000000 | GIF button disabled; neutral fill/stroke mapped to currentColor |
| compose-gif-pill-filled.svg | GIF pill | res/drawable/ic_vector_gif_pill.xml | #000000 | evenOdd fill rule; GIF format badge; neutral fill/stroke mapped to currentColor |
| compose-gif-pill-outline.svg | GIF pill (outline) | res/drawable/ic_vector_gif_pill_stroke.xml | #000000 | evenOdd fill rule; GIF format badge, outlined; neutral fill/stroke mapped to currentColor |
| compose-emoji-outline.svg | Emoji (outline) | res/drawable/ic_vector_smile_circle.xml | #000000 | evenOdd fill rule; Emoji picker; neutral fill/stroke mapped to currentColor |
| compose-emoji-filled.svg | Emoji (filled) | res/drawable/ic_vector_smile_circle_fill.xml | #000000 | evenOdd fill rule; Emoji picker, active; neutral fill/stroke mapped to currentColor |
| compose-emoji-people.svg | Emoji / people | res/drawable/ic_vector_smile_people.xml | #000000 | Reaction picker; neutral fill/stroke mapped to currentColor |
| compose-schedule.svg | Schedule post | res/drawable/ic_vector_schedule.xml | #000000 | evenOdd fill rule; Schedule composer action; neutral fill/stroke mapped to currentColor |
| compose-schedule-calendar.svg | Schedule (calendar) | res/drawable/ic_vector_calendar_schedule_stroke.xml | #000000 | evenOdd fill rule; Calendar-based scheduling; neutral fill/stroke mapped to currentColor |
| compose-clock.svg | Clock / timer | res/drawable/ic_vector_clock.xml | #000000 | evenOdd fill rule; Delay scheduling; neutral fill/stroke mapped to currentColor |
| compose-location-filled.svg | Location (filled) | res/drawable/ic_vector_location.xml | #000000 | evenOdd fill rule; Tag location; neutral fill/stroke mapped to currentColor |
| compose-location-outline.svg | Location (outline) | res/drawable/ic_vector_location_stroke.xml | #000000 | evenOdd fill rule; Tag location, outlined; neutral fill/stroke mapped to currentColor |
| compose-location-current.svg | Current location | res/drawable/ic_vector_location_current.xml | #000000 | evenOdd fill rule; Use current position; neutral fill/stroke mapped to currentColor |
| compose-alt-text-filled.svg | ALT text (filled) | res/drawable/ic_vector_alt.xml | #ff000000 | Image description; neutral fill/stroke mapped to currentColor |
| compose-alt-text.svg | ALT text (composer) | res/drawable/ic_vector_alt_compose.xml | #000000 | Image description in composer; neutral fill/stroke mapped to currentColor |
| compose-plus.svg | Plus | res/drawable/ic_vector_plus.xml | #000000 | Generic add; neutral fill/stroke mapped to currentColor |
| compose-plus-circle-outline.svg | Add circle | res/drawable/ic_vector_plus_circle.xml | #000000 | evenOdd fill rule; Add attachment; neutral fill/stroke mapped to currentColor |
| compose-plus-circle-filled.svg | Add circle (filled) | res/drawable/ic_vector_plus_circle_fill.xml | #000000 | evenOdd fill rule; Add attachment, filled; neutral fill/stroke mapped to currentColor |
| compose-attachment.svg | Attachment | res/drawable/ic_vector_attachment.xml | #ff000000 | Attach file; neutral fill/stroke mapped to currentColor |
| compose-clip.svg | Paperclip | res/drawable/ic_vector_clip_stroke.xml | #000000 | Attach file, outlined; neutral fill/stroke mapped to currentColor |
| compose-trash-filled.svg | Delete (filled) | res/drawable/ic_vector_trashcan.xml | #000000 | evenOdd fill rule; Discard draft; neutral fill/stroke mapped to currentColor |
| compose-trash-outline.svg | Delete (outline) | res/drawable/ic_vector_trashcan_stroke.xml | #000000 | evenOdd fill rule; Discard draft, outlined; neutral fill/stroke mapped to currentColor |
| compose-pencil-filled.svg | Pencil (filled) | res/drawable/ic_vector_pencil.xml | #000000 | Edit draft; neutral fill/stroke mapped to currentColor |
| compose-pencil-outline.svg | Pencil (outline) | res/drawable/ic_vector_pencil_stroke.xml | #000000 | evenOdd fill rule; Edit draft, outlined; neutral fill/stroke mapped to currentColor |
| compose-undo.svg | Undo | res/drawable/ic_vector_undo.xml | #000000 | Undo edit; neutral fill/stroke mapped to currentColor |
| compose-redo.svg | Redo | res/drawable/ic_vector_redo.xml | #000000 | group transform preserved; Redo edit; uses mirrored group transform; neutral fill/stroke mapped to currentColor |
| compose-draw.svg | Draw | res/drawable/ic_vector_draw.xml | #ff000000 | Draw on media; neutral fill/stroke mapped to currentColor |
| compose-text-size.svg | Text size | res/drawable/ic_vector_text_size.xml | #000000 | evenOdd fill rule; Font size control; neutral fill/stroke mapped to currentColor |
| compose-bulleted-list.svg | Bulleted list | res/drawable/ic_vector_bulleted_list.xml | #000000 | List formatting; neutral fill/stroke mapped to currentColor |
| compose-poll.svg | Poll (two options) | res/drawable/ic_vector_bar_chart_horizontal.xml | #000000 | evenOdd fill rule; Composer poll button; same vector as action-views-horizontal; neutral fill/stroke mapped to currentColor |
| compose-poll-outline.svg | Poll (two options, outline) | res/drawable/ic_vector_bar_chart_horizontal_stroke.xml | #000000 | evenOdd fill rule; Composer poll button, outlined; neutral fill/stroke mapped to currentColor |

## Verification

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| verify-badge-outline.svg | Verified badge (outline) | res/drawable/ic_vector_verified.xml | #000000 | evenOdd fill rule; Generic verification; neutral fill/stroke mapped to currentColor |
| verify-badge-stroke.svg | Verified badge (stroke) | res/drawable/ic_vector_verified_stroke.xml | #000000 | evenOdd fill rule; Outlined verification; neutral fill/stroke mapped to currentColor |
| verify-badge-blue.svg | Verified (blue) | res/drawable/ic_vector_verified_blue.xml | #1d9bf0 | Blue check, X premium / legacy; original colors preserved (not tintable) |
| verify-badge-gold.svg | Verified (gold) | res/drawable/ic_vector_verified_gold.xml | #000000, #d18800 | evenOdd fill rule; Gold check, organization; original colors preserved (not tintable) |
| verify-badge-government.svg | Verified (government) | res/drawable/ic_vector_verified_government.xml | #ff000000 | evenOdd fill rule; Government check; neutral fill/stroke mapped to currentColor |
| verify-badge-business.svg | Verified (business gradient) | res/drawable/ic_vector_verified_business.xml | @drawable/$ic_vector_verified_business__0, @drawable/$ic_vector_verified_business__1, #d18800 | evenOdd fill rule; Business check with gradient layers; original colors preserved (not tintable); linear gradient resolved from $ic_vector_verified_business__1.xml; linear gradient resolved from $ic_vector_verified_business__0.xml |
| verify-badge-gray.svg | Verified (gray) | res/drawable/ic_vector_verified_gray.xml | #000000 | evenOdd fill rule; Inactive / generic check; neutral fill/stroke mapped to currentColor |
| verify-checkmark.svg | Checkmark | res/drawable/ic_vector_checkmark.xml | #000000 | Generic confirmation; neutral fill/stroke mapped to currentColor |
| verify-checkmark-circle-outline.svg | Check in circle | res/drawable/ic_vector_checkmark_circle.xml | #000000 | evenOdd fill rule; Confirmed state; neutral fill/stroke mapped to currentColor |
| verify-checkmark-circle-filled.svg | Check in circle (filled) | res/drawable/ic_vector_checkmark_circle_fill.xml | #000000 | evenOdd fill rule; Confirmed state, filled; neutral fill/stroke mapped to currentColor |

## Brand

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| brand-x.svg | X logo | res/drawable/ic_vector_x.xml | #ff000000 | evenOdd fill rule; App logo / tab icon; neutral fill/stroke mapped to currentColor |
| brand-x-white.svg | X logo (white) | res/drawable/ic_logo_x.xml | #ffffff | evenOdd fill rule; White X mark for dark surfaces; neutral fill/stroke mapped to currentColor |
| brand-twitter-bird.svg | Twitter bird | res/drawable/ic_vector_twitter.xml | #000000 | evenOdd fill rule; Legacy brand mark; neutral fill/stroke mapped to currentColor |
| brand-xai.svg | xAI logo | res/drawable/ic_vector_xai.xml | #000000 | xAI brand mark; neutral fill/stroke mapped to currentColor |
| brand-xai-outline.svg | xAI logo (outline) | res/drawable/ic_vector_xai_stroke.xml | #000000 | evenOdd fill rule; xAI outlined brand; neutral fill/stroke mapped to currentColor |
| brand-x-premium.svg | X Premium | res/drawable/ic_vector_xpremium.xml | #000000 | evenOdd fill rule; Premium subscription mark; neutral fill/stroke mapped to currentColor |
| brand-x-premium-outline.svg | X Premium (outline) | res/drawable/ic_vector_xpremium_stroke.xml | #000000 | evenOdd fill rule; Premium mark, outlined; neutral fill/stroke mapped to currentColor |
| brand-xchat-outline.svg | X Chat | res/drawable/ic_vector_xchat_stroke.xml | #ff000000 | evenOdd fill rule; X Chat mark; neutral fill/stroke mapped to currentColor |
| brand-grok-bot.svg | Grok bot logo | res/drawable/ic_vector_grok_bot_logo.xml | #000000 | evenOdd fill rule; Grok assistant avatar; neutral fill/stroke mapped to currentColor |

## Media controls

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| media-play-filled.svg | Play (filled) | res/drawable/ic_vector_play.xml | #000000 | Video/audio play; neutral fill/stroke mapped to currentColor |
| media-play-circle-outline.svg | Play in circle | res/drawable/ic_vector_play_circle.xml | #000000 | evenOdd fill rule; Play button; neutral fill/stroke mapped to currentColor |
| media-play-circle-filled.svg | Play in circle (filled) | res/drawable/ic_vector_play_circle_fill.xml | #000000 | evenOdd fill rule; Play button, filled; neutral fill/stroke mapped to currentColor |
| media-pause-filled.svg | Pause (filled) | res/drawable/ic_vector_pause.xml | #000000 | Playback pause; neutral fill/stroke mapped to currentColor |
| media-player-play.svg | Player play | res/drawable/ic_vector_player_play.xml | #000000 | Full-screen player play; neutral fill/stroke mapped to currentColor |
| media-player-pause.svg | Player pause | res/drawable/ic_vector_player_pause.xml | #000000 | Full-screen player pause; neutral fill/stroke mapped to currentColor |
| media-stop.svg | Stop | res/drawable/ic_vector_stop.xml | #000000 | Playback stop; neutral fill/stroke mapped to currentColor |
| media-skip-forward.svg | Skip forward | res/drawable/ic_vector_skip_forward.xml | #000000 | Next track; neutral fill/stroke mapped to currentColor |
| media-skip-back.svg | Skip back | res/drawable/ic_vector_skip_rewind.xml | #000000 | Previous track; neutral fill/stroke mapped to currentColor |
| media-skip-forward-10s.svg | Forward 10 seconds | res/drawable/ic_vector_skip_forward_10s.xml | #00000000, #000000 | stroke paths; Seek +10s; neutral fill/stroke mapped to currentColor |
| media-skip-back-10s.svg | Back 10 seconds | res/drawable/ic_vector_skip_rewind_10s.xml | #00000000, #000000 | stroke paths; Seek -10s; neutral fill/stroke mapped to currentColor |
| media-fast-forward.svg | Fast forward | res/drawable/ic_vector_fastforward.xml | #ff000000 | Speed control; neutral fill/stroke mapped to currentColor |
| media-rewind.svg | Rewind | res/drawable/ic_vector_rewind.xml | #000000 | Speed control; neutral fill/stroke mapped to currentColor |
| media-sound.svg | Sound on | res/drawable/ic_vector_sound.xml | #000000 | evenOdd fill rule; Volume control; neutral fill/stroke mapped to currentColor |
| media-sound-off.svg | Sound off | res/drawable/ic_vector_sound_off.xml | #000000 | evenOdd fill rule; Mute; neutral fill/stroke mapped to currentColor |
| media-sound-filled.svg | Sound (filled) | res/drawable/ic_vector_sound_fill.xml | #000000 | evenOdd fill rule; Volume, filled; neutral fill/stroke mapped to currentColor |
| media-speaker.svg | Speaker | res/drawable/ic_vector_speaker.xml | #000000 | Audio output; neutral fill/stroke mapped to currentColor |
| media-speaker-off.svg | Speaker off | res/drawable/ic_vector_speaker_off.xml | #000000 | Muted output; neutral fill/stroke mapped to currentColor |
| media-mic-filled.svg | Microphone (filled) | res/drawable/ic_vector_microphone.xml | #000000 | Spaces / voice; neutral fill/stroke mapped to currentColor |
| media-mic-outline.svg | Microphone (outline) | res/drawable/ic_vector_microphone_stroke.xml | #000000 | Voice input; neutral fill/stroke mapped to currentColor |
| media-mic-off.svg | Microphone muted | res/drawable/ic_vector_microphone_stroke_off.xml | #000000 | evenOdd fill rule; Voice input disabled; neutral fill/stroke mapped to currentColor |
| media-captions-filled.svg | Captions (filled) | res/drawable/ic_vector_closedcaptioning.xml | #000000 | evenOdd fill rule; Closed captions on; neutral fill/stroke mapped to currentColor |
| media-captions-outline.svg | Captions (outline) | res/drawable/ic_vector_closedcaptioning_stroke.xml | #000000 | evenOdd fill rule; Closed captions; neutral fill/stroke mapped to currentColor |
| media-expand.svg | Expand media | res/drawable/ic_vector_media_expand.xml | #000000 | Fullscreen enter; neutral fill/stroke mapped to currentColor |
| media-collapse.svg | Collapse media | res/drawable/ic_vector_media_collapse.xml | #000000 | Fullscreen exit; neutral fill/stroke mapped to currentColor |
| media-video-expand.svg | Expand video | res/drawable/ic_vector_video_expand.xml | #000000 | Fullscreen enter (video); neutral fill/stroke mapped to currentColor |
| media-video-collapse.svg | Collapse video | res/drawable/ic_vector_video_collapse.xml | #000000 | Fullscreen exit (video); neutral fill/stroke mapped to currentColor |
| media-playback-speed.svg | Playback speed | res/drawable/ic_vector_media_playback_speed.xml | #000000 | Speed menu; neutral fill/stroke mapped to currentColor |
| media-video-camera-filled.svg | Video camera (filled) | res/drawable/ic_vector_camera_video.xml | #000000 | evenOdd fill rule; Start video; neutral fill/stroke mapped to currentColor |
| media-video-camera-outline.svg | Video camera (outline) | res/drawable/ic_vector_camera_video_stroke.xml | #000000 | evenOdd fill rule; Start video, outlined; neutral fill/stroke mapped to currentColor |
| media-live.svg | Live badge | res/drawable/ic_vector_live.xml | #fff, #f91880 | evenOdd fill rule; Live broadcast indicator (pink); original colors preserved (not tintable) |
| media-live-filled.svg | Live badge (filled) | res/drawable/ic_vector_live_fill.xml | #000000 | Live broadcast indicator; neutral fill/stroke mapped to currentColor |
| media-live-camera.svg | Go live camera | res/drawable/ic_vector_camera_live_stroke.xml | #000000 | Start live broadcast; neutral fill/stroke mapped to currentColor |
| media-screen-share.svg | Screen share | res/drawable/ic_vector_screen_share.xml | #000000 | Share screen; neutral fill/stroke mapped to currentColor |
| media-cast-connected.svg | Cast connected | res/drawable/ic_vector_media_cast_connected.xml | #ff000000 | Cast target; neutral fill/stroke mapped to currentColor |

## Common UI

| SVG filename | Semantic name | Source XML path in decoded APK | Original fillColor | Notes |
| --- | --- | --- | --- | --- |
| misc-close.svg | Close | res/drawable/ic_vector_close.xml | #000000 | Dismiss dialog / sheet; neutral fill/stroke mapped to currentColor |
| misc-close-circle-outline.svg | Close circle | res/drawable/ic_vector_close_circle.xml | #000000 | evenOdd fill rule; Dismiss, outlined; neutral fill/stroke mapped to currentColor |
| misc-close-circle-filled.svg | Close circle (filled) | res/drawable/ic_vector_close_circle_fill.xml | #000000 | evenOdd fill rule; Dismiss, filled; neutral fill/stroke mapped to currentColor |
| misc-close-tight.svg | Close (tight viewport) | res/drawable/ic_vector_close_nomargin.xml | #000000 | Close with no padding; neutral fill/stroke mapped to currentColor |
| misc-chevron-down.svg | Chevron down | res/drawable/ic_vector_chevron_down.xml | #000000 | Expand menu; neutral fill/stroke mapped to currentColor |
| misc-chevron-up.svg | Chevron up | res/drawable/ic_vector_chevron_up.xml | #000000 | Collapse menu; neutral fill/stroke mapped to currentColor |
| misc-chevron-left.svg | Chevron left | res/drawable/ic_vector_chevron_left.xml | #000000 | Previous / back; neutral fill/stroke mapped to currentColor |
| misc-chevron-right.svg | Chevron right | res/drawable/ic_vector_chevron_right.xml | #000000 | Next; neutral fill/stroke mapped to currentColor |
| misc-chevron-right-small.svg | Chevron right (small) | res/drawable/ic_vector_chevron_right_small.xml | #000000 | Compact next; neutral fill/stroke mapped to currentColor |
| misc-arrow-left.svg | Arrow left | res/drawable/ic_vector_arrow_left.xml | #000000 | Back navigation; neutral fill/stroke mapped to currentColor |
| misc-arrow-right.svg | Arrow right | res/drawable/ic_vector_arrow_right.xml | #000000 | Forward navigation; neutral fill/stroke mapped to currentColor |
| misc-arrow-up.svg | Arrow up | res/drawable/ic_vector_arrow_up.xml | #000000 | Scroll to top; neutral fill/stroke mapped to currentColor |
| misc-arrow-down.svg | Arrow down | res/drawable/ic_vector_arrow_down.xml | #000000 | Scroll / download; neutral fill/stroke mapped to currentColor |
| misc-arrow-up-left.svg | Arrow up-left | res/drawable/ic_vector_arrow_up_left.xml | #000000 | External / diagonal; neutral fill/stroke mapped to currentColor |
| misc-arrow-up-right.svg | Arrow up-right | res/drawable/ic_vector_arrow_up_right.xml | #000000 | Open in new; neutral fill/stroke mapped to currentColor |
| misc-reply-arrow-curved.svg | Curved reply arrow | res/drawable/ic_vector_arrow_left_curved.xml | #ffffff | Reply affordance; neutral fill/stroke mapped to currentColor |
| misc-arrow-right-curved.svg | Curved forward arrow | res/drawable/ic_vector_arrow_right_curved.xml | #71767b | clip-path preserved as SVG clipPath; Forward / share affordance; original colors preserved (not tintable) |
| misc-rotate.svg | Rotate 360 | res/drawable/ic_vector_arrow_360_rotate.xml | #000000 | Refresh / rotate; neutral fill/stroke mapped to currentColor |
| misc-menu.svg | Hamburger menu | res/drawable/ic_vector_menu.xml | #000000 | Drawer toggle; neutral fill/stroke mapped to currentColor |
| misc-grid.svg | Grid | res/drawable/ic_vector_grid.xml | #ff000000 | Gallery / layout switch; neutral fill/stroke mapped to currentColor |
| misc-hash.svg | Hashtag | res/drawable/ic_vector_hash.xml | #000000 | Trends / topics; neutral fill/stroke mapped to currentColor |
| misc-topics.svg | Topics | res/drawable/ic_vector_topics.xml | #000000 | evenOdd fill rule; Topics browse; neutral fill/stroke mapped to currentColor |
| misc-filter-filled.svg | Filter (filled) | res/drawable/ic_vector_filter.xml | #000000 | Timeline filter; neutral fill/stroke mapped to currentColor |
| misc-filter.svg | Filter | res/drawable/ic_vector_filter_fill.xml | #000000 | Timeline filter; neutral fill/stroke mapped to currentColor |
| misc-globe-filled.svg | Globe (filled) | res/drawable/ic_vector_globe.xml | #000000 | evenOdd fill rule; Public audience; neutral fill/stroke mapped to currentColor |
| misc-globe-outline.svg | Globe (outline) | res/drawable/ic_vector_globe_stroke.xml | #000000 | Public audience, outlined; neutral fill/stroke mapped to currentColor |
| misc-moon.svg | Moon | res/drawable/ic_vector_moon.xml | #ff000000 | Dark mode; neutral fill/stroke mapped to currentColor |
| misc-link.svg | Link (chain) | authored from dom/profile.html (`data-testid="UserUrl"`) | #0f1419 | Profile website glyph in x-web's header; neutral fill mapped to currentColor |
| misc-location.svg | Location pin | authored from dom/profile.html (`data-testid="UserLocation"`) | #0f1419 | Profile meta row's location glyph; neutral fill mapped to currentColor |
| misc-calendar.svg | Calendar | authored from dom/profile.html (`data-testid="UserJoinDate"`) | #0f1419 | Profile meta row's join-date glyph; neutral fill mapped to currentColor |
| misc-briefcase.svg | Briefcase | authored from dom/business-profile.html (`data-testid="UserProfessionalCategory"`) | #0f1419 | Professional category glyph before the category name; neutral fill mapped to currentColor |
| misc-fan-label.svg | FanLabel | authored from dom/communities.html (the "Fan account" chip's `parody-mask.92274f0505cce95ba.svg`) | #9FB5C3 / #536471 | Parody/commentary/fan chip glyph after an account's name; both tones mapped to currentColor |
| misc-balloon.svg | Balloon | authored from dom/nasa-profile.html (`data-testid="UserBirthdate"`) | #0f1419 | Profile birth-date glyph ("Born October 1, 1958"); neutral fill mapped to currentColor |
| misc-sun.svg | Sun | res/drawable/ic_vector_sun_stroke.xml | #000000 | evenOdd fill rule; Light mode; neutral fill/stroke mapped to currentColor |
| misc-sparkle-filled.svg | Sparkle (filled) | res/drawable/ic_vector_sparkle.xml | #000000 | AI / Grok highlight; neutral fill/stroke mapped to currentColor |
| misc-sparkle-outline.svg | Sparkle (outline) | res/drawable/ic_vector_sparkle_stroke.xml | #000000 | evenOdd fill rule; AI highlight, outlined; neutral fill/stroke mapped to currentColor |
| misc-star-filled.svg | Star (filled) | res/drawable/ic_vector_star.xml | #000000 | Favorite; neutral fill/stroke mapped to currentColor |
| misc-star-outline.svg | Star (outline) | res/drawable/ic_vector_star_stroke.xml | #000000 | Favorite, outlined; neutral fill/stroke mapped to currentColor |
| misc-lock-filled.svg | Lock (filled) | res/drawable/ic_vector_lock.xml | #000000 | evenOdd fill rule; Protected content; neutral fill/stroke mapped to currentColor |
| misc-lock-outline.svg | Lock (outline) | res/drawable/ic_vector_lock_stroke.xml | #000000 | evenOdd fill rule; Protected content, outlined; neutral fill/stroke mapped to currentColor |
| misc-info.svg | Information | res/drawable/ic_vector_information_circle.xml | #000000 | evenOdd fill rule; Info tooltip; neutral fill/stroke mapped to currentColor |
| misc-help.svg | Help | res/drawable/ic_vector_help_circle.xml | #000000 | evenOdd fill rule; Help center; neutral fill/stroke mapped to currentColor |
| misc-error.svg | Error | res/drawable/ic_vector_error_circle_fill.xml | #000000 | evenOdd fill rule; Error state; neutral fill/stroke mapped to currentColor |
| misc-history.svg | History | res/drawable/ic_vector_history.xml | #000000 | Recent activity; neutral fill/stroke mapped to currentColor |
| misc-inbox.svg | Inbox | res/drawable/ic_vector_inbox.xml | #00000000, #ff000000 | stroke paths; Notifications inbox; neutral fill/stroke mapped to currentColor |
| misc-drafts.svg | Drafts | res/drawable/ic_vector_drafts.xml | #000000 | evenOdd fill rule; Saved drafts; neutral fill/stroke mapped to currentColor |
| misc-reader.svg | Reader | res/drawable/ic_vector_reader.xml | #ff000000 | Article reader mode; neutral fill/stroke mapped to currentColor |
| misc-book.svg | Book | res/drawable/ic_vector_book.xml | #000000 | Reading list / articles; neutral fill/stroke mapped to currentColor |
| misc-reload.svg | Reload | res/drawable/ic_vector_reload.xml | #000000 | Refresh timeline; neutral fill/stroke mapped to currentColor |

## Main navigation resource names found (inference)

The APK was decoded resource-only, so there are no smali/Compose bytecode references proving which drawable is bound to each tab. Names are inferred from Android resource names and the decoded string table (detail_home = Home, drawer_lists = Lists, all_bookmarks = All Bookmarks, home_direct_messages = Messages, etc.).

| UI item | Android resource name(s) found | Confidence |
| --- | --- | --- |
| Home | ic_vector_home, ic_vector_home_stroke, ic_vector_topic_home (topic avatar, not navigation) | High for first two; low for topic_home |
| Explore / Search | ic_vector_search, ic_vector_search_stroke, ic_vector_search_shortcut, ic_vector_search_nomargin | High for search icons; shortcut variants medium |
| Communities | ic_vector_communities, ic_vector_communities_stroke | High |
| Notifications | ic_vector_notifications, ic_vector_notifications_stroke, ic_vector_notification_bell_dot | High |
| Messages / DMs | ic_vector_messages, ic_vector_messages_stroke, ic_vector_compose_dm | High |
| Grok | ic_vector_grok_icon, ic_vector_grok_icon_filled, ic_vector_xai_grok_tab, ic_vector_xai_grok_tab_stroke | Medium-high: many Grok variants exist; exact tab binding cannot be proven from resources alone |
| Bookmarks | ic_vector_bookmark, ic_vector_bookmark_stroke, ic_vector_bookmark_collections | High for bookmark; medium for collections |
| Lists | ic_vector_lists, ic_vector_lists_stroke, ic_vector_compose_lists | High for lists; compose_lists is creation action |
| Profile | ic_vector_person, ic_vector_person_stroke, ic_vector_account | Medium-high: person/account glyphs are the only profile-like vectors; no named ic_vector_profile resource |
| More | ic_vector_more, ic_vector_more_circle, ic_vector_overflow, ic_vector_menu | High for more/overflow; menu is drawer |
| Compose FAB | ic_vector_compose, ic_vector_write, ic_vector_quill, ic_vector_feather | Medium: several compose metaphors present |

## Conversion caveats

- ic_vector_verified_business.xml uses two @drawable/$ic_vector_verified_business__* linear-gradient fills; these were resolved from the corresponding Android gradient XML files into SVG gradients. Substitute currentColor if your renderer lacks gradient support.
- ic_vector_grok_icon, ic_vector_grok_shortcut, ic_vector_grok_text and ic_vector_arrow_right_curved contain clip-path elements. The clip geometry is copied verbatim into SVG clipPath definitions; the finite clip on arrow_right_curved is intentional in the source.
- ic_vector_redo uses a mirrored group (scaleX="-1", pivot 12); the SVG uses an equivalent transform list.
- Stroke-only paths (e.g. ic_vector_grok_create, ic_vector_notification_bell_dot) have no Android fillColor; SVG uses fill="none" plus original stroke attributes.
- Some files are intentionally two-tone (ic_vector_grok_shortcut: black circle + white mark; ic_vector_live: pink + white). These are not tintable with currentColor.
- Android alpha/fillAlpha/strokeAlpha values are emitted as SVG opacity attributes. No trimPathEnd animation was converted; no selected file depends on it for static appearance.

Open preview.html for a side-by-side dark/light QA view (SVGs are inlined so currentColor inherits the preview foreground).

## Window controls (authored, not from the APK)

The client-side titlebar (`src/shell/titlebar.rs`) needs caption glyphs the X
asset set does not contain. These four are drawn to match Windows 11's 10x10
caption glyphs with 1px hairlines, and are stroke-based with
`currentColor`, so GPUI tints them like the rest.

| SVG filename | Glyph | Notes |
| --- | --- | --- |
| misc-window-minimize.svg | minimize | 1px horizontal bar |
| misc-window-maximize.svg | maximize | 10x10 hollow square |
| misc-window-restore.svg | restore | front square plus the top and right edges of the square behind |
| misc-window-close.svg | close | two 1px diagonals |

`misc-media-stack` — the two-card badge x-web draws in the corner of a media-grid cell whose post carries more than one item (traced from the live 2026 search Media grid).
