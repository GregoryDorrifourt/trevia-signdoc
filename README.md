# Trevia SignDoc

Démonstrateur local sans dépendances. Utiliser uniquement des PDF fictifs de confiance, avec Node 22 ou supérieur.

    node --test
    node demo.mjs /chemin/exemple.pdf DEVIS

Remplacer DEVIS par BAT pour tester l’autre accord. Ouvrir le lien du terminal, vérifier le PDF, saisir un nom fictif, cocher l’accord, demander le code et le recopier depuis le terminal. Télécharger le relevé JSON. Rouvrir le lien initial après actualisation. Un processus traite une invitation en mémoire. L’arrêt efface son état.

## Avant tout usage client

- Définir le niveau de signature selon le risque. Le test ne vérifie aucune identité. Le JSON est modifiable et le PDF original reste inchangé.
- Authentifier l’atelier, vérifier les coordonnées du destinataire et son pouvoir de représentation. Prévoir un canal OTP distinct du lien et contrôler l’accès avant affichage des documents confidentiels.
- Déployer sous HTTPS. Persister les invitations, limiter les essais et envois par destinataire et origine, invalider les anciennes versions, finaliser en transaction unique. Aucun code ni lien secret dans les journaux.
- Conserver le PDF exact, le consentement, les événements datés et les justificatifs de vérification dans un dossier de preuve scellé et horodaté. Remettre une copie durable aux parties. Pour une signature qualifiée, intégrer un service qualifié vérifié dans les listes de confiance européennes.
- Documenter finalités, base légale, information des personnes, durées de conservation, suppression, accès et sous-traitants. Faire valider le parcours juridique et la sécurité avant ouverture.

## Interface atelier locale

Lancer `node start.mjs` et ouvrir le lien atelier affiché dans le terminal (port 3081). Garder ce lien privé. Le rouvrir en cas de rechargement. Le mode historique demo.mjs reste indépendant.

Importer un PDF fictif de confiance (10 Mio maximum, contrôle du préfixe uniquement), indiquer la référence, les coordonnées fictives et le message. Vérifier l’aperçu puis ouvrir le lien client sur le même poste. Le code est affiché dans le terminal. Revenir au suivi pour récupérer le relevé ou annuler une invitation en attente.

Limite de 25 demandes par processus, conservées uniquement en mémoire. Pour un même type, une même référence et une même adresse e-mail (sans distinction de casse), l’atelier demande confirmation avant de remplacer une invitation en attente. Le remplacement invalide son lien et son code. Si la référence ou l’adresse change, annuler manuellement l’ancienne invitation. Aucun envoi réel. Le lien atelier donne accès à toutes les demandes. Tests avec `node --test` sans ouverture de port.
