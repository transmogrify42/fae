---
title: PKI
description: Let people sign in with personal certificates and smart cards.
---

If your organization gives people personal certificates, for example on their employee badge, they can use them to sign in to Fae. They don't need a password, and you don't have to add each person, because everyone with a valid certificate can sign in.

You can use PKI for your own virtual desktops and for a shared server. If your organization doesn't issue certificates yet, another [sign-in method](/fae/administration/server/setup/#sign-in-methods) is easier to set up.

## Setup

Certificates are issued by an authority. Get the certificate of this authority as a file, and start the setup on the server:

```sh
fae auth add pki        # for your own virtual desktops
sudo fae auth add pki   # on a shared server
```

For your own virtual desktops, also enter the name in your certificate, so that you are the owner. This command shows it:

```sh
openssl x509 -in me.pem -noout -subject
```

On a shared server, restart the service with `sudo systemctl restart fae`, so that browsers offer the right certificates. You can also do the setup under **Authentication** in the [admin console](/fae/administration/server/admin-console/).

## Signing in

In a browser, people open the address of the server, and choose their certificate from a list.

In the Fae app, it depends on where the certificate is:

```sh
# In a file
fae connect server:work --certificate zoe.pem

# On a smart card
fae connect server:work --smart-card
```

On macOS and Windows, the certificate can also be in the keychain or in the Windows certificate store. Use `--my-certificate` then.

For a smart card, install [OpenSC](https://github.com/OpenSC/OpenSC) on the computer with the card reader. If the card comes with its own software, name its library, such as `--smart-card=/usr/lib/library.so`.

## Settings

The setup writes this file. For your own virtual desktops, it is `~/.config/fae/certificates.toml`. You can change it, for example to turn off passwords:

```toml title="/etc/fae/certificates.toml"
# Who issues certificates to people
authorities = "/etc/fae/people-ca.pem"

# The rest is optional.
# Lists of revoked certificates
revoked = ["/etc/fae/revoked.pem"]
# Or "email", or "principal-name" from Active Directory
person = "common-name"
# zoe@example.com uses the Linux account zoe
domain = "example.com"
# No passwords next to this
passwords = false
```

If a certificate is stolen, the authority puts it on a list of revoked certificates. With `revoked`, nobody can sign in with one of those. New lists are used right away. Replace a list before it expires, because nobody can sign in with a certificate after that.

The account `fae` needs permission to read the file with the authorities. Restart the service after you change that file.

## Groups

The organizational units in a certificate count as groups. You can [share with them](/fae/administration/users/groups/#groups-from-your-provider), and use them in [policies](/fae/administration/security/policies/).
