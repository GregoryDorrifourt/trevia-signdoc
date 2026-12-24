# Trevia Lab — SignDoc V2.1

Application autonome de demande d'accord pour les devis et les BAT. Backend Rust (Axum), SQLite, interface HTML/CSS/JavaScript sans compilation front ni PHP. Un seul conteneur. **Mode simulation par défaut.**

## Nouveautés V2.1

- Pour un devis, l’atelier joint les **CGV applicables au format PDF** (2 Mio maximum) en plus du devis. Le client les télécharge, vérifie leur empreinte dans le navigateur et coche l’acceptation. Le serveur refuse l’accord sans cette acceptation et l’empreinte exacte. Le PDF des CGV est stocké avec le devis, sans dépendance à une page web modifiable. Utiliser un PDF exporté des CGV en vigueur, fourni par Trevia Lab ; aucune rédaction automatique de CGV.
- Le bouton de validation du devis mentionne l'obligation de paiement. Le BAT conserve son parcours distinct, sans CGV supplémentaires.
- Après accord, en mode réel, une confirmation Brevo part automatiquement vers l’adresse du destinataire avec le PDF annoté et, pour un devis, les CGV. L’accord est enregistré avant l’appel réseau. En simulation, aucun mail n’est envoyé. Le statut de confirmation est affiché dans l’atelier. En cas d’état réservé ou incertain, vérifier Brevo puis envoyer manuellement les documents depuis l’atelier si nécessaire (pas de réémission automatique).
- Les nouvelles tables SQLite sont créées au démarrage sans modifier les anciennes preuves. Pour un ancien devis non signé qui n’a pas de CGV archivées, créer une nouvelle invitation en remplacement. Les anciens BAT et accords restent consultables.
- Ne pas inclure de données sensibles inutiles dans les documents envoyés par mail. Le relevé JSON détaillé reste accessible uniquement dans SignDoc.

## Parcours

- Atelier `/atelier` : clé d'accès, import d'un PDF (10 Mio maximum), type DEVIS/BAT, référence, email, téléphone facultatif, message. Création d'un lien de 24 h. En mode réel, envoi explicite depuis l'atelier (jamais lors de la création).
- Client : lien personnel, OTP SMS valable 5 min, consultation du PDF original, nom déclaré, consentement et accord. Le PDF ne devient disponible qu'après l'OTP. Le client peut récupérer sa copie après nouvelle vérification pendant 7 jours après signature.
- Atelier : recherche, suivi des 200 dernières invitations, remplacement d'une invitation active, révocation, téléchargement de l'original, du PDF annoté et du relevé JSON. En simulation, le code se lit dans l'atelier après actualisation, et aucun message n'est envoyé.
- L'original est conservé sans réécriture. La copie comporte une page d'accord, avec référence, nom déclaré, date et empreinte. Les caractères non ASCII ont une translittération limitée sur cette page ; le nom exact est conservé dans le JSON.
- Relevé JSON : empreintes SHA-256 des deux PDF, consentement exact, événements datés UTC, indication de simulation et sceau HMAC SHA-256. Les documents et la preuve sont écrits ensemble en transaction.

## 1. Tester localement

Rust 1.100, cargo, Node pour la vérification syntaxique JS uniquement.

```bash
cargo test --locked
cargo build --locked
node --check public/client.js
node --check public/atelier.js
cargo run --locked -- init-secrets
```

La dernière commande génère trois valeurs aléatoires : `ADMIN_TOKEN` (à conserver dans le gestionnaire de mots de passe et à saisir sur `/atelier`), `SIGNDOC_ADMIN_HASH` (à configurer sur le serveur) et `SIGNDOC_KEY` (clé de scellement/liaison, à conserver durablement et sauvegarder séparément). Ne jamais committer ni partager ces valeurs. Ne pas régénérer la clé sur chaque déploiement.

```bash
cp .env.example .env
chmod 600 .env
# éditer .env : SIGNDOC_ORIGIN=http://127.0.0.1:8080,
# SIGNDOC_MODE=simulation, renseigner SIGNDOC_ADMIN_HASH et SIGNDOC_KEY
set -a; source .env; set +a
SIGNDOC_BIND=127.0.0.1:8080 cargo run --locked
```

Ouvrir http://127.0.0.1:8080/atelier. Utiliser uniquement des coordonnées et PDF fictifs. Le test HTTP `python scripts/smoke-http.py` (httpx et reportlab) vérifie un parcours réel en local et le rejet d’une preuve/documents altérés. Lancer aussi, facultativement, le test navigateur : `python scripts/smoke-browser.py` (Playwright, Chromium et reportlab requis, adapter CHROMIUM_PATH si nécessaire).

Avec Docker Compose (sur une machine équipée) : `docker compose up --build`; même URL, stockage persistant. Le port est lié au loopback. `docker compose down` ne supprime pas le volume, ne pas ajouter `-v`.

## 2. Déploiement de recette Coolify

Ne pas remplacer le service PHP actuel ni pointer `sign.trevialab.fr` sur cette version avant recette. V1 et ses données restent indépendantes.

1. Dans le dépôt Git existant `trevia-signdoc`, créer une branche dédiée `feat/signdoc-v2`, depuis un état propre. Extraire cette archive dans un dossier **distinct**. Vérifier les fichiers, copier le contenu de V2 (y compris les fichiers cachés) dans la branche, retirer les anciens fichiers PHP/JS versionnés. Conserver la sauvegarde du code et des secrets V1 hors dépôt. Ne jamais copier `signdoc-private.php`, `atelier-prive.txt` ou un fichier de base dans Git. Vérifier `git status` et `git diff --cached --stat` avant le commit. Pousser la branche, pas master.
2. Dans Coolify, créer une **nouvelle application** via la GitHub App `trevia-lab-deploy` (ajouter ce dépôt à l'installation GitHub App si nécessaire), branche `feat/signdoc-v2`, stratégie Dockerfile, répertoire `/`, Dockerfile `/Dockerfile`, port interne 8080, sans publication directe du port hôte.
3. Domaine de test proposé : `https://sign-test.trevialab.fr` (A vers le VPS, HTTPS via Traefik, résolveur OVH DNS si utilisé dans votre configuration). Pas d'accès HTTP public non chiffré. Désactiver l'indexation. Ne pas modifier le domaine de production.
4. Sur le VPS, créer le dossier dédié à la recette : `sudo install -d -m 700 -o 10001 -g 10001 /data/trevia/signdoc-staging`. Dans Persistent Storage, monter ce chemin hôte vers `/data` dans le conteneur. Ne pas réutiliser le dossier de production. Vérifier après déploiement que le montage est effectif et inscriptible par UID 10001.
5. Variables Coolify (runtime, pas build) : `SIGNDOC_ORIGIN=https://sign-test.trevialab.fr` (sans slash), `SIGNDOC_MODE=simulation`, `SIGNDOC_ADMIN_HASH` et `SIGNDOC_KEY` (valeurs spécifiques à la recette), `SIGNDOC_ADMIN_NAME` (libellé atelier). Les paramètres `SIGNDOC_DB=/data/signdoc.sqlite` et `SIGNDOC_BIND=0.0.0.0:8080` sont définis par le Dockerfile.
6. Healthcheck HTTP GET `/healthz` sur 8080. Attention : `/` n'est pas une page d'accueil utilisable sans lien personnel.
7. Déployer, vérifier HTTPS, créer une invitation fictive, tester OTP, erreur de code, document, consentement, réouverture et export ; vérifier que la base persiste après redéploiement. Tester le webhook de push sur la branche de recette avec un commit sans changement : `git commit --allow-empty -m "test: auto deploy"; git push`. Activer Auto Deploy sur l'application si nécessaire.

## 3. Sauvegardes et vérification

SQLite stocke les PDF, le statut et les preuves. Le fichier actif utilise WAL ; ne pas copier seulement le fichier `.sqlite` pendant l'exécution. Pour une sauvegarde cohérente, utiliser le binaire `backup` :

```bash
# Depuis le VPS ; remplacer NOM_CONTENEUR par le nom réel.
name="NOM_CONTENEUR"
stamp=$(date -u +%Y%m%dT%H%M%SZ)
sudo docker exec "$name" /usr/local/bin/trevia-signdoc backup "/data/backup-$stamp.sqlite"
sudo install -d -m 700 /var/lib/trevia-backup/signdoc
sudo docker cp "$name:/data/backup-$stamp.sqlite" "/var/lib/trevia-backup/signdoc/backup-$stamp.sqlite"
sudo chmod 600 "/var/lib/trevia-backup/signdoc/backup-$stamp.sqlite"
sudo docker exec "$name" rm "/data/backup-$stamp.sqlite"
```

Intégrer le fichier exporté au dépôt Restic chiffré, avec rétention adaptée et test de restauration isolé. Sauvegarder la configuration et la clé `SIGNDOC_KEY` dans un emplacement sécurisé distinct. La clé doit être la même pour vérifier les preuves et préserver les liens. Ne pas sauvegarder les secrets en clair dans Git. Aucun timer ni dépôt Restic n'a été modifié dans ce ZIP.

Pour restaurer : arrêter l'application cible, restaurer vers un **nouveau dossier**, propriétaire 10001 et droits 700, renommer la copie `signdoc.sqlite`, s'assurer qu'aucun vieux `-wal`/`-shm` n'est présent, réutiliser les secrets correspondant à la sauvegarde, démarrer et vérifier les données. Ne jamais effectuer une restauration de test sur la base de production.

Vérifier localement les trois artefacts d'un accord, avec la clé serveur chargée dans l'environnement :

```bash
cargo run --locked -- verify-receipt preuve.json original.pdf accord.pdf
# Pour un nouveau devis V2.1 :
cargo run --locked -- verify-receipt preuve.json original.pdf accord.pdf CGV.pdf
```

Cette vérification prouve uniquement la cohérence du sceau interne et des empreintes, pas l'identité indépendante du signataire.

## 4. Envois réels : étape séparée

Une fois la recette effectuée, créer l'application de production avec un volume et des secrets propres. Le mode `live` exige HTTPS et les paramètres `BREVO_API_KEY`, `BREVO_SENDER_EMAIL` (expéditeur vérifié) et `BREVO_SMS_SENDER` (identifiant SMS autorisé, crédits nécessaires). API HTTPS Brevo : `/v3/smtp/email` et `/v3/transactionalSMS/send` ; pas de serveur SMTP ni d'OVH SMS dans cette V2. Tester un vrai email et SMS vers soi avant toute invitation client. Un envoi accepté par l'API ne garantit pas la livraison. Les échecs incertains d’invitation ne sont pas automatiquement rejoués ; vérifier les journaux Brevo avant de recréer une invitation. Pour une confirmation d’accord incertaine, envoyer manuellement les documents après vérification, sans recréer de signature. Les deux modes filtrent les données séparément, mais utiliser des volumes et clés distincts reste recommandé.

Après validation, migrer le domaine `sign.trevialab.fr` vers le service V2, configurer `SIGNDOC_ORIGIN` avec ce domaine et la branche `master`, activer Auto Deploy, faire un test complet HTTPS, puis intégrer la sauvegarde à la routine Trevia. Garder V1 et ses anciens liens/documents accessibles de manière maîtrisée jusqu'à archivage. Le ZIP ne convertit pas la base MySQL V1, ne reprend pas ses invitations, n'envoie aucun email et ne pousse aucun commit.

### Copie cachée des emails transactionnels

La variable facultative `SIGNDOC_BCC_EMAIL` accepte une seule adresse email sans nom d’affichage, par exemple `archive@example.org`. Une valeur absente, vide ou composée uniquement d’espaces désactive la copie. Si l’adresse est invalide, le démarrage échoue sans afficher sa valeur.

En mode réel, SignDoc ajoute cette adresse au champ natif `bcc` de la requête Brevo pour chaque invitation et confirmation de devis ou de BAT. La copie inclut les mêmes liens et pièces jointes, dont le document signé et les CGV éventuelles. Utiliser une boîte à accès restreint. Si l’adresse figure déjà parmi les destinataires, SignDoc ne l’ajoute pas une seconde fois, même si la casse diffère. Aucun email ne part en simulation. Les SMS restent indépendants.

## 5. Sécurité et limites à connaître

Accès atelier par secret aléatoire 256 bits (seul SHA-256 configuré), sans compte nominatif ni MFA atelier. Liens authentifiés HMAC dans le fragment URL (pas dans les chemins HTTP), sessions en mémoire du navigateur 30 min, OTP à usage unique ; délai 60 s entre demandes, 4 envois par phase, blocage après 5 erreurs et quotas journaliers globaux et par destinataire. Origine stricte pour les API, aucun CORS ouvert, en-têtes no-store/noindex/CSP. Le secret atelier doit rester privé, limiter son accès réseau si possible sans empêcher les clients d'accéder à leurs liens. Le serveur stocke les données sur disque sans chiffrement applicatif ; les accès root et aux sauvegardes doivent être contrôlés. Les PDF sont fournis par un atelier de confiance, pas par les clients ; aucune analyse antivirus ni neutralisation générale de contenu actif. Le système est conçu pour un petit volume et une instance unique, avec suivi des 200 derniers dossiers. Pas de purge automatique des documents, ni comptes multiples ni audit externe. Définir une politique d'archivage, de conservation et de suppression des données avant les vrais clients.

**Ce n'est pas une signature numérique PAdES ni une signature qualifiée/avancée certifiée eIDAS.** Un OTP vérifie la possession du canal, pas l'identité certaine du titulaire. Le HMAC est contrôlé par le serveur et l'heure est celle du serveur ; aucune autorité de confiance ni horodatage tiers. Ne pas assimiler le PDF annoté à un PDF signé cryptographiquement. Outil de validation commerciale simple ; sa fiabilité doit pouvoir être démontrée. Définir les règles de conservation, remise sur demande et protection des données applicables aux contrats Trevia Lab.

## Recette du téléphone et des codes SMS

Au démarrage, SQLite crée la table `pending_phones` si nécessaire. Un mobile absent est représenté par une chaîne vide dans `invitations.phone`. Seul le dernier numéro proposé reste en attente jusqu'à validation du code. Un renvoi remplace le code et conserve les compteurs. Après validation, le numéro est fixe. La preuve atelier conserve le numéro complet. Le téléchargement signataire vérifie le sceau puis fournit une copie masquée avec son propre sceau, sans réécrire les anciennes preuves.

1. En simulation, créer un BAT avec mobile et un devis avec CGV sans mobile, puis inverser les cas. Vérifier le refus des numéros invalides. Pour le mobile connu, contrôler les quatre derniers chiffres, le message de contact et l'absence du numéro complet dans les réponses et le relevé client.
2. Pour le mobile absent, saisir un numéro fictif, demander le code, recharger, attendre la fin du délai et corriger le numéro. Vérifier le rejet du premier code et l'acceptation du dernier. Vérifier le verrouillage du mobile à la réouverture et l'origine du numéro dans la preuve. Contrôler consentement, CGV et téléchargements.
3. Sur iPhone et iPad Safari, Mac Safari puis Android Chrome, noter appareil, version et réglages. En simulation, taper et coller un code à zéro initial, contrôler le bouton après cinq puis six chiffres et l'absence de soumission automatique. Tester aussi le délai de renvoi après rechargement et l'expiration à cinq minutes.
4. Uniquement après accord explicite de Greg pour les envois réels, vérifier la dernière ligne du SMS (domaine de SIGNDOC_ORIGIN, espace, dièse et code reçu). Sur Safari, placer le curseur dans le champ et essayer la suggestion native. Sur Mac, vérifier la réception via Messages. La suggestion dépend du système, du clavier, du navigateur et des réglages de transfert. Sur Android, tester le clavier disponible. Aucune API WebOTP requise. Toujours vérifier la saisie manuelle et le clic explicite. Consigner les résultats sans code, lien personnel ni numéro complet.
