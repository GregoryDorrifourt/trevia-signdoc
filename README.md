# Trevia SignDoc

## Recette OVH avec PHP et MySQL

Cette version est à tester avec des documents fictifs. Aucun envoi réel par défaut. Le serveur Node reste disponible pour la démo locale et utilise un stockage distinct.

1. Prévoir un sous-domaine HTTPS dédié avec un dossier racine propre (par exemple /signdoc), un parent privé en dehors de tous les sites, et une base MySQL dédiée. Vérifier Apache 2.4 avec rewrite et headers, PHP 8.2 ou supérieur, PDO MySQL, mbstring et cURL avec HTTPS et SMTPS. Pour les PDF de 10 Mio, prévoir upload_max_filesize ≥ 10M, post_max_size ≥ 12M, max_allowed_packet ≥ 16 Mio et assez de mémoire PHP.
2. Importer backend/schema.sql dans la base vide via phpMyAdmin. Les PDF sont des BLOB en base. Surveiller la capacité et limiter les droits courants à SELECT, INSERT et UPDATE sur cette base.
3. Depuis le dépôt local, lancer `node backend/setup.mjs` une seule fois. Conserver le lien atelier complet avec son fragment secret dans un gestionnaire de mots de passe. Conserver aussi la clé HMAC. Sa perte invalide les liens et empêche de vérifier les anciens relevés.
4. Copier backend/config.example.php par FTP sécurisé sous le nom signdoc-private.php dans le parent privé du dossier racine, en dehors du dépôt. Remplir origin (URL HTTPS sans slash final), dsn, user, password, admin_hash et key. Conserver live à false. Le lien atelier utilise le secret brut, le fichier privé contient son empreinte. Ne jamais partager ce lien. Pour le révoquer, remplacer uniquement admin_hash par une nouvelle empreinte.
5. Déployer le dépôt avec .htaccess. Activer la redirection HTTPS sur le domaine avant usage. Vérifier que /backend/schema.sql, /.git/config et /README.md sont interdits et que les réponses incluent les en-têtes de protection. Vérifier le chargement du logo et des deux interfaces. L’accès direct à /atelier.html sans fragment ne donne aucune donnée.
6. Sur Mac, copier le lien atelier complet depuis le gestionnaire de mots de passe et lancer `pbpaste | node backend/check.mjs` (Node 22+). Le script refuse les redirections et le mode réel. Il laisse trois demandes fictives dans la base. Effacer le presse-papiers après usage. Vérifier aussi manuellement la lecture d’un vrai PDF fictif dans le navigateur. Après demande du code, actualiser le suivi atelier pour voir les six chiffres.

## Envois et limites

Le mode réel nécessite le serveur SMTP avec TLS implicite sur 465, son compte, son mot de passe, son expéditeur et les paramètres OVH SMS Europe (service, application, secret, consumer key et expéditeur autorisé). Vérifier la disponibilité des sorties réseau sur l’offre. Tester les deux prestataires avec des coordonnées internes autorisées avant tout usage client. Le passage à live=true sépare les demandes des deux modes. Le bouton Envoyer le mail demande confirmation. Le bouton SMS déclenche une demande de code. Un accusé du prestataire ne garantit pas la livraison. Vérifier côté prestataire en cas de réponse ambiguë avant toute nouvelle tentative.

Le lien atelier est un secret partagé sans gestion de comptes. Le lien client permet de consulter le PDF avant le code. Le contrôle PDF porte sur son préfixe et son empreinte. Le relevé HMAC utilise une clé détenue par le serveur. Il ne modifie pas le PDF et ne constitue pas un horodatage tiers. Avant production, prévoir authentification nominative, contrôle avant lecture, limitation globale des envois, journal de preuve, remise des copies, sauvegardes, purge et validation juridique du parcours. Les données persistent sans purge automatique.

## Démo Node locale

Démonstrateur local sans dépendances. Utiliser uniquement des PDF fictifs de confiance, avec Node 22 ou supérieur.

    node --test
    node demo.mjs /chemin/exemple.pdf DEVIS

Remplacer DEVIS par BAT pour tester l’autre accord. Ouvrir le lien du terminal, vérifier le PDF, saisir un nom fictif, cocher l’accord, demander le code et le recopier depuis le terminal. Télécharger le relevé JSON. Rouvrir le lien initial après actualisation. Un processus traite une invitation en mémoire. L’arrêt efface son état.

### Limites de la démo Node

- Définir le niveau de signature selon le risque. Le test ne vérifie aucune identité. Le JSON est modifiable et le PDF original reste inchangé.
- Authentifier l’atelier, vérifier les coordonnées du destinataire et son pouvoir de représentation. Prévoir un canal OTP distinct du lien et contrôler l’accès avant affichage des documents confidentiels.
- Déployer sous HTTPS. Persister les invitations, limiter les essais et envois par destinataire et origine, invalider les anciennes versions, finaliser en transaction unique. Aucun code ni lien secret dans les journaux.
- Conserver le PDF exact, le consentement, les événements datés et les justificatifs de vérification dans un dossier de preuve scellé et horodaté. Remettre une copie durable aux parties. Pour une signature qualifiée, intégrer un service qualifié vérifié dans les listes de confiance européennes.
- Documenter finalités, base légale, information des personnes, durées de conservation, suppression, accès et sous-traitants. Faire valider le parcours juridique et la sécurité avant ouverture.

### Interface atelier locale

Lancer `node start.mjs` et ouvrir le lien atelier affiché dans le terminal (port 3081). Garder ce lien privé. Le rouvrir en cas de rechargement. Le mode historique demo.mjs reste indépendant.

Importer un PDF fictif de confiance (10 Mio maximum, contrôle du préfixe uniquement), indiquer la référence, les coordonnées fictives et le message. Vérifier l’aperçu puis ouvrir le lien client sur le même poste. Le code est affiché dans le terminal. Revenir au suivi pour récupérer le relevé ou annuler une invitation en attente.

Limite de 25 demandes par processus, conservées uniquement en mémoire. Pour un même type, une même référence et une même adresse e-mail (sans distinction de casse), l’atelier demande confirmation avant de remplacer une invitation en attente. Le remplacement invalide son lien et son code. Si la référence ou l’adresse change, annuler manuellement l’ancienne invitation. Aucun envoi réel. Le lien atelier donne accès à toutes les demandes. Tests avec `node --test` sans ouverture de port.
