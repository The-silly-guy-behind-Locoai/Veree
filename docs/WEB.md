# Web apps with std.web

```sh
veree new --web my_site && cd my_site
veree test main.vr                 # no network, no database
veree run main.vr 127.0.0.1:8080   # needs `sqlite3` and `od`
```

The first run makes `session.key` (closed to other users) and `app.db`; both are in `.gitignore`. A fuller app, with a login, per-user rows and a JSON API, is `examples/web_notes`.

## How a request goes

Routes are data, tagged with your own sum type. The server loop and the handlers are yours, so a handler may read files and databases:

```
match web_app.begin(&app, web_input.incoming(&request, now(), count)):
    Done(reply): web_app.send(request, reply)
    Run(ctx): web_app.send(request, web_app.finish(&app, &ctx, handle(&app, &ctx)))
```

`begin` routes, decodes the path, query and form, opens the session, checks the form token, and answers 400, 403, 404, 405, 413, 414 and 431 itself. `handle` is a `match` on `ctx.route`, so a route without a handler does not compile. `finish` applies your layout and adds headers and the cookie. Why not handlers as function values: they are pure (V0161), so they could not reach a database.

A test hands text to the same functions: `web_app.begin(&app, web_input.parse(Untrusted("GET / HTTP/1.1"), 1000, 1))`.

## Modules

| Module | Holds |
| --- | --- |
| `std.web` | `Ctx` (`param`, `query`, `form`, `reader`, `user`, `sign_in`, `sign_out`), `Reply` (`page`, `html`, `text`, `json`, `typed`, `redirect`, `fail`, `not_found`, `.with_status`, `.with_header`, `.with_session`) |
| `std.web_app` | `App`, `app(routes)`, `get`, `post`, `route(method, ...)`, `begin`, `finish`, `send`, `shown` |
| `std.web_input` | `incoming`, `parse`, `Limits` |
| `std.web_router` | patterns `/notes/:id`, `/files/*rest`; `path(pattern, values)` builds an address |
| `std.web_forms` | `Reader`: `text`, `number`, `ticked`, `complain`; `why(wrong, name)` |
| `std.web_page` | `Theme`, `Kit` (alert, nav, field, form, table, pages), `layout`, `css`, `security_headers` |
| `std.web_session` | signed cookie sessions, form tokens, `key_file` |
| `std.web_data`, `std.web_rows` | tables on std.sql: `create`, `setup`, `find`, `list`, `count`, `insert`, `update`, `delete`; `read` a form into a row; paging |
| `std.web_static` | `file(folder, name)` |

## Replacing parts

Every part is a field of the app; assign your own. A function from another module is wrapped in a lambda.

| Part | How |
| --- | --- |
| routes | `web_app.app([web_app.get("/", Home), web_app.route("PUT", "/x", X)])` |
| layout | `app.layout = fn(s: web_page.Shell) -> Html: theme.layout(s)` |
| header above pages | `app.header = Html("<nav>...</nav>")` |
| theme | `var t = web_page.theme()`, change fields (`t.extra` is your own CSS), `app.theme = t` |
| your own stylesheet instead | `app.style_path = ""`, and a `<link>` in your own layout |
| one component | `app.kit.alert = my_alert` (also `nav`, `field`, `form`, `table`, `pages`) |
| error pages | `app.on_error = my_page` (`fn(web_app.Problem) -> web.Reply`) |
| unknown paths | `app.on_missing = my_missing` |
| before routing, after a handler | `app.before`, `app.after` |
| limits | `app.limits.body = 10000000` (also `target`, `headers`, `fields`, `field`) |
| headers on every reply | `app.headers` |
| sessions | `app.sessions.key`, `.cookie`, `.seconds`, `.secure` |
| storage | `web_data` only makes `sql.Statement` values; run them yourself, or do not use it |

Function values are pure: a layout, component or hook cannot log or read a database. Do that in your loop or handler.

While `style_path` is set, a `GET` of that address is answered with `web_page.css(&app.theme)` before any route is looked for.

## Sessions

A session is a cookie signed with HMAC-SHA256: the visitor can read it and cannot change it, so put no secrets in it. `ctx.sign_in(name)` gives a session under a new name; keep it with `reply.with_session(session)`.

- The server stores nothing, so **signing out cannot revoke a copied cookie**: it works until it ends (`sessions.seconds`, a day). Keep that short where it matters, change the key to end every session, or keep a list of ended sessions in your database.
- A cookie holds at most 3,800 bytes (`web_session.most_cookie()`). A larger session makes the reply a 500 that says so; ask first with `session.fits(&app.sessions)`, and keep large data in the database.
- `Secure` is on. Browsers allow it on `localhost`; Safari does not, so set `app.sessions.secure = false` only while developing over plain HTTP.
- `random` is not for secrets. `key_file` and `new_key` read `/dev/urandom` through `od`. Session names are HMACs of the time and a request count, so give `incoming` a number that grows.

## Safety defaults, and how to give one up

| Default | Given up by |
| --- | --- |
| A request that changes something needs the form token (`_csrf` field or `X-CSRF-Token` header) | `web_app.post(...).without_csrf_check()` |
| `redirect` stays on the site | `redirect_off_site` |
| Static names are plain and symbolic links are refused | `file_following_links` |
| `Content-Security-Policy` without inline scripts or styles, no framing, `nosniff`, `no-store` on pages | `app.headers`, or `.with_header` on one reply |
| Text from a request reaches HTML only through `Html.escape` | `Html(...)` takes your own text only. A plain `Str` inside an `Html` text is **not** escaped, so escape anything that came from your data: `Html.escape(Untrusted(s))` |

Put `only` on every data call (`web_data.delete(&table, id, &own(user))`), so a visitor cannot touch another's row by guessing its number.

## What is not there

- File uploads (`multipart/form-data`) and static images: request and file text is UTF-8.
- Streaming, keep-alive, WebSockets; one request is handled at a time.
- Passwords: use `std.crypto.pbkdf2_sha256` with a salt per user, and `ct_equal`.
- Views (`--target web`) cannot call a server yet. A built page has inline scripts, so to serve one give that reply its own `Content-Security-Policy` (not tried in a browser).
- Over HTTPS use `http.Server.listen_tls`.
