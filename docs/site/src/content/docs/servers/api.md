---
title: The management API
description: Do everything that the console does from a program.
sidebar:
  order: 6
---

1. Create a token:

   ```sh
   sudo fae service token monitoring
   ```

2. Allow what it can do in `/etc/fae/policy.cedar`. The token's name is the name of the person in the policy:

   ```cedar
   permit (
     principal == Fae::Person::"monitoring",
     action == Fae::Action::"observe",
     resource
   );
   ```

3. Send requests:

   ```sh
   curl -H "Authorization: Bearer $TOKEN" https://server/api/status
   curl -H "Authorization: Bearer $TOKEN" "https://server/api/history?days=30"
   curl -H "Authorization: Bearer $TOKEN" https://server/api/orders \
     -d '{"does": "announce", "text": "The servers restart at 18:00."}'
   curl -H "Authorization: Bearer $TOKEN" https://server/api/people \
     -d '{"does": "block", "who": "andy"}'
   ```

## Orders

| Order | Effect |
| --- | --- |
| `{"does": "end", "server": "render-1", "display": 3}` | Ends a desktop and its programs |
| `{"does": "announce", "text": "…"}` | Shows a message on all desktops. `server` and `display` limit it |
| `{"does": "rest", "server": "render-1", "rests": true}` | Keeps new desktops away from a server, until `false` |
| `{"does": "turn", "server": "render-1", "on": false}` | Turns a server off or on |
| `{"does": "sign-out", "person": "zoe"}` | Makes someone sign in again everywhere |

`server` is needed only with a gateway. If an order fails, the status isn't 200, and `problem` in the response has the reason.

## People

`/api/people` lists everyone, the groups and the ways to sign in. The token needs the action `administer`. Send one of these there
to change something:

| Change | Effect |
| --- | --- |
| `{"does": "block", "who": "andy"}` | Ends someone's connections and keeps them out, until `unblock` |
| `{"does": "add-to-group", "group": "team", "members": ["andy"]}` | Puts people into a group |
| `{"does": "remove-from-group", "group": "team", "members": ["andy"]}` | Takes them out. With an empty list, the group goes |
| `{"does": "add-alias", "name": "andy", "identities": ["andy@example.com"]}` | Says who is the same person |
| `{"does": "remove-alias", "name": "andy", "identities": []}` | Takes that back |

A group is `group:team` where a person could be meant too.

## Remove a token

```sh
sudo fae service token monitoring --remove
```
