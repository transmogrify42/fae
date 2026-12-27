---
title: API
description: Watch and manage your servers from a script or another program.
---

The API lets your own programs do what you can do in the [admin console](/fae/administration/server/admin-console/). Your monitoring could read how busy the servers are, or
a script could keep new virtual desktops away from a server before you update it. It uses plain HTTPS requests with JSON. This page shows how to
get access, and lists everything that you can ask for.

## Access tokens

1. Create a token on the server. The name is up to you:

   ```sh
   sudo fae service token monitoring
   ```

2. Allow what the program needs. In policies, a token is a person with the token's name:

   ```cedar title="/etc/fae/policy.cedar"
   permit (
     principal == Fae::Person::"monitoring",
     action == Fae::Action::"observe",
     resource
   );
   ```

   `observe` is for reading, `manage` for orders, and `administer` for people.

3. Send the token with each request:

   ```sh
   curl -H "Authorization: Bearer $TOKEN" https://server/api/status
   ```

When you no longer need it, `sudo fae service token monitoring --remove` ends it.

## Status and history

| Address | Response |
| --- | --- |
| `/api/status` | All servers and virtual desktops now, with their load and who is connected |
| `/api/history?days=30` | How much virtual desktops and servers were used |
| `/api/people` | Everyone, the groups and the ways to sign in. This needs `administer` |

## Servers and virtual desktops

Send one of these to `/api/orders`:

| Order | Effect |
| --- | --- |
| `{"does": "end", "server": "render-1", "display": 3}` | Ends a virtual desktop and its programs |
| `{"does": "announce", "text": "…"}` | Shows a message on all virtual desktops. `server` and `display` limit it |
| `{"does": "rest", "server": "render-1", "rests": true}` | Keeps new virtual desktops away from a server, until `false` |
| `{"does": "turn", "server": "render-1", "on": false}` | Turns a server off or on |
| `{"does": "sign-out", "person": "zoe"}` | Makes someone sign in again everywhere |

For example:

```sh
curl -H "Authorization: Bearer $TOKEN" https://server/api/orders \
  -d '{"does": "announce", "text": "The servers restart at 18:00."}'
```

`server` is only needed with a gateway. If an order fails, the status isn't 200, and `problem` in the response says why.

## Users and groups

Send one of these to `/api/people`:

| Change | Effect |
| --- | --- |
| `{"does": "block", "who": "andy"}` | Ends someone's connections and keeps them out, until `unblock` |
| `{"does": "add-to-group", "group": "team", "members": ["andy"]}` | Puts people into a group |
| `{"does": "remove-from-group", "group": "team", "members": ["andy"]}` | Takes them out. With an empty list, the group goes |
| `{"does": "add-alias", "name": "andy", "identities": ["andy@example.com"]}` | Says who is the same person |
| `{"does": "remove-alias", "name": "andy", "identities": []}` | Takes that back |

Where a person or a group could be meant, write a group as `group:team`.
