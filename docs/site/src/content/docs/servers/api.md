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

## Remove a token

```sh
sudo fae service token monitoring --remove
```
