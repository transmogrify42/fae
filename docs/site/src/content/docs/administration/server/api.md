---
title: API
description: Watch and manage your servers from a script or another program.
---

With the API, a program can do what you do in the [admin console](/fae/administration/server/admin-console/). For example, your monitoring can check how busy the servers are, or a script can warn people and update one server after another every night.

You send normal HTTPS requests, and get answers in JSON.

## Access tokens

A program signs in with a token instead of a password:

1. Create a token on the server. Give it a name that tells you what it is for:

   ```sh
   sudo fae service token monitoring
   ```

2. Allow what the program needs with a [policy](/fae/administration/security/policies/). The token is a person with the name that you chose:

   ```cedar title="/etc/fae/policy.cedar"
   permit (
     principal == Fae::Person::"monitoring",
     action == Fae::Action::"observe",
     resource
   );
   ```

   `observe` is enough to read the status and history. For changes to servers and virtual desktops, also allow `manage`, and for users and groups `administer`.

3. Send the token with each request:

   ```sh
   curl -H "Authorization: Bearer $TOKEN" https://server/api/status
   ```

Anyone who has the token can do the same as the program, so keep it secret. To make it invalid, run `sudo fae service token monitoring --remove`.

## Status and history

Get one of these addresses:

| Address | Response |
| --- | --- |
| `/api/status` | All servers and virtual desktops at this moment, how busy they are, and who is connected |
| `/api/history?days=30` | How much virtual desktops and servers were used in the past 30 days |
| `/api/people` | All users, groups and sign-in methods. The token needs `administer` |

## Servers and virtual desktops

To change something, send one of these to `/api/orders`:

| Request | Effect |
| --- | --- |
| `{"does": "end", "server": "render-1", "display": 3}` | Ends a virtual desktop with all its programs |
| `{"does": "announce", "text": "…"}` | Shows a message on all virtual desktops, or only on one with `server` and `display` |
| `{"does": "rest", "server": "render-1", "rests": true}` | Stops new virtual desktops on a server. Use `false` to allow them again |
| `{"does": "turn", "server": "render-1", "on": false}` | Turns a server off, or on with `true` |
| `{"does": "sign-out", "person": "zoe"}` | Makes someone sign in again everywhere |

For example, this shows a message to everyone:

```sh
curl -H "Authorization: Bearer $TOKEN" https://server/api/orders \
  -d '{"does": "announce", "text": "The servers restart at 18:00."}'
```

You need `server` only if you have a gateway. If a request fails, its status isn't 200, and `problem` in the answer contains the reason.

## Users and groups

To change users and groups, send one of these to `/api/people`:

| Request | Effect |
| --- | --- |
| `{"does": "block", "who": "andy"}` | Disconnects someone, and doesn't let them in again until you send `unblock` |
| `{"does": "add-to-group", "group": "team", "members": ["andy"]}` | Adds people to a group. If it doesn't exist, it is created |
| `{"does": "remove-from-group", "group": "team", "members": ["andy"]}` | Removes people from a group. With an empty list, the group is deleted |
| `{"does": "add-alias", "name": "andy", "identities": ["andy@example.com"]}` | Links several accounts to one person |
| `{"does": "remove-alias", "name": "andy", "identities": []}` | Removes these links |

To block a whole group, write `group:team` instead of a person's name.
