# Veloce sur un serveur, avec votre téléphone

*English version below.*

Il vous faut un VPS Linux (Debian ou Ubuntu), connecté en SSH avec votre utilisateur, et environ
quinze minutes.

## 1. Un nom gratuit (DuckDNS)

Sur <https://www.duckdns.org>, connectez-vous, choisissez un nom (par exemple `monnom`) et mettez
l'adresse IP de votre VPS dans « current ip ». Votre adresse est `monnom.duckdns.org`. Ouvrez les
ports **80** et **443** dans le pare-feu de votre hébergeur. N'ouvrez pas le port 7878.

## 2. Installer Veloce

```sh
curl -fsSL https://github.com/L0Wigh/veloce/releases/latest/download/install.sh | sh -s -- --service
```

L'installateur lance Veloce en service et fait en sorte qu'il continue après votre déconnexion. S'il
affiche `sudo loginctl enable-linger …`, tapez cette commande. Si ensuite la commande `veloce` est
introuvable, déconnectez-vous et reconnectez-vous.

## 3. HTTPS

Le plus simple est **Caddy** : il obtient et renouvelle le certificat tout seul.

```sh
veloce web caddy --domain monnom.duckdns.org
```

Ajoutez le bloc affiché à la fin de `/etc/caddy/Caddyfile`, puis `sudo systemctl reload caddy`
et `veloce doctor`. Les autres sites du fichier ne changent pas.

### Variante : nginx et certbot

```sh
veloce web nginx --domain monnom.duckdns.org
```

La commande enregistre votre adresse et affiche quoi faire, dans l'ordre :

```sh
sudo apt install nginx certbot python3-certbot-nginx
sudo certbot certonly --nginx -d monnom.duckdns.org --deploy-hook "systemctl reload nginx"
veloce web nginx --domain monnom.duckdns.org | sudo tee /etc/nginx/sites-available/veloce
sudo ln -s /etc/nginx/sites-available/veloce /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
veloce doctor
```

## 4. Appairer votre téléphone

```sh
veloce pair
```

Scannez le QR code avec l'appareil photo du téléphone. Pas d'appareil photo ? Ouvrez
`https://monnom.duckdns.org` et tapez le code affiché. Il sert une seule fois, pendant 5 minutes.

Au premier passage, un assistant vous aide à choisir votre IA, à la connecter (abonnement ou clé
API), puis à créer votre premier bot. Tout se passe dans l'app.

Autre appareil : sur un appareil déjà connecté, **Réglages → Appareils → Ajouter un appareil**.

## 5. Mettre Veloce sur l'écran d'accueil

- Android (Chrome) : menu ⋮, puis « Ajouter à l'écran d'accueil » ou « Installer l'application ».
- iPhone, iPad (Safari) : bouton Partager, puis « Sur l'écran d'accueil ». Si l'icône demande un
  code, créez-en un nouveau comme ci-dessus.

## Retirer un appareil

**Réglages → Appareils → Révoquer** : il est déconnecté aussitôt. « Révoquer tous les autres » ne
garde que celui que vous utilisez. Téléphone perdu et aucun autre appareil connecté ? Sur le
serveur, `veloce pair`, connectez un navigateur, puis révoquez le téléphone. Un appareil inutilisé
pendant 90 jours est oublié.

**Un appareil connecté peut approuver des commandes sur votre serveur.** Ne partagez jamais un QR
code, un lien ou un code d'appairage.

## En cas de problème

`veloce doctor` dit ce qui ne va pas. Le journal : `journalctl --user -u veloce`. Mise à jour :
`veloce update`.

---

# Veloce on a server, with your phone

1. At <https://www.duckdns.org>, pick a name and point it to your VPS address. Open ports 80 and
   443 (not 7878).
2. Install: `curl -fsSL https://github.com/L0Wigh/veloce/releases/latest/download/install.sh | sh -s -- --service`.
   If it prints a `sudo loginctl enable-linger` line, run it, so that veloce survives your logout.
3. `veloce web caddy --domain yourname.duckdns.org`, then follow what it prints (Caddy gets the
   certificate by itself; `veloce web nginx` if you use nginx). Check with `veloce doctor`.
4. `veloce pair`, then scan the QR code (or type the code on the site). Single use, 5 minutes.
   The first time, an assistant helps you connect your AI and make your first bot. Further devices:
   **Settings → Devices → Add a device**.
5. Home screen: Android, browser menu → "Add to Home screen"; iPhone, Share → "Add to Home
   Screen".
6. Revoke: **Settings → Devices → Revoke**. Lost your only device? Run `veloce pair`, connect a
   browser, revoke the old one. A paired device can approve commands on your server: never share a
   pairing QR code, link or code.
