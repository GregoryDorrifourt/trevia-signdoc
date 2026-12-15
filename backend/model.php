<?php
declare(strict_types=1);

function queryDb(string $sql, array $params = []): PDOStatement {
    global $db;
    $statement = $db->prepare($sql);
    $statement->execute($params);
    return $statement;
}

function statusOf(array $row, int $now): string {
    return match (true) {
        $row['receipt'] !== null => 'Signée',
        $row['revoked'] !== null => 'Annulée',
        $row['attempts'] >= 5 => 'Bloquée',
        $row['expires'] <= $now => 'Expirée',
        default => 'En attente',
    };
}

function info(array $row): array {
    return ['id'=>$row['id'], 'type'=>$row['kind'], 'consent'=>$row['consent'],
        'sha256'=>$row['sha256'], 'created'=>(int)$row['created'], 'expires'=>(int)$row['expires'],
        'simulation'=>(bool)$row['simulation']];
}

function mac(string $value): string {
    global $config;
    return hash_hmac('sha256', $value, hex2bin($config['key']));
}

function linkFor(string $id): string {
    global $config;
    return $config['origin'].'/#'.$id.'.'.mac('link:'.$id);
}

// Le secret serveur et la date du dernier envoi permettent de vérifier sans stocker le code.
function otpFor(string $id, int $time): string {
    $value = hexdec(substr(mac("otp:$id:$time"), 0, 12)) % 1000000;
    return sprintf('%06d', $value);
}

function field(array $input, string $key): string {
    return is_string($input[$key] ?? null) ? trim($input[$key]) : '';
}

function createInvitation(): void {
    global $config, $db;
    $file = $_FILES['pdf'] ?? [];
    if (($file['error'] ?? null) !== UPLOAD_ERR_OK || $file['size'] > 10485760 || !is_uploaded_file($file['tmp_name'])) {
        fail('PDF requis, 10 Mio maximum.');
    }
    $pdf = file_get_contents($file['tmp_name']);
    if (!$pdf || !str_starts_with($pdf, '%PDF-')) fail('PDF invalide.');
    $kind = field($_POST, 'type');
    $ref = field($_POST, 'ref');
    $email = field($_POST, 'email');
    $phone = preg_replace('/[ .-]/', '', field($_POST, 'phone'));
    $phone = preg_replace('/^0([67][0-9]{8})$/D', '+33$1', $phone);
    $message = field($_POST, 'message');
    $replace = field($_POST, 'replace');
    if (!in_array($kind, ['DEVIS','BAT'], true) || !filter_var($email, FILTER_VALIDATE_EMAIL)
        || strlen($email)>254 || !preg_match('/^\+[1-9][0-9]{7,14}$/D', $phone)
        || $ref==='' || mb_strlen($ref)>80 || preg_match('/[[:cntrl:]]/', $ref)
        || $message==='' || mb_strlen($message)>3000 || !mb_check_encoding([$message,$ref], 'UTF-8')) {
        fail('Vérifiez la référence, le message et les coordonnées. Utilisez le format +33 pour le mobile.');
    }
    $consent = $kind==='BAT' ? 'Je valide ce bon à tirer et autorise la fabrication selon cette version.'
        : 'J’accepte ce devis, son prix et ses conditions. Bon pour accord.';
    $key = hash('sha256', json_encode([!$config['live'],$kind,mb_strtoupper($ref),strtolower($email)], JSON_THROW_ON_ERROR));
    $id = bin2hex(random_bytes(32));
    $db->beginTransaction();
    $old = queryDb('SELECT id,receipt,revoked,attempts,expires FROM invitations WHERE active_key=? FOR UPDATE', [$key])->fetch();
    $now = time()*1000;
    $pending = $old && statusOf($old,$now)==='En attente';
    if ($replace!=='' && (!$pending || $old['id']!==$replace)) fail('Invitation modifiée. Actualisez le suivi.',409);
    if ($pending && $replace==='') {
        $db->rollBack();
        respond(['id'=>$old['id'],'type'=>$kind,'ref'=>$ref,'email'=>$email],409);
    }
    if ($old) queryDb('UPDATE invitations SET active_key=NULL,revoked=? WHERE id=?', [$pending?$now:null,$old['id']]);
    queryDb('INSERT INTO invitations (id,active_key,kind,ref,email,phone,message,consent,sha256,pdf,created,expires,simulation)
        VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)', [$id,$key,$kind,$ref,$email,$phone,$message,$consent,hash('sha256',$pdf),
        $pdf,$now,$now+86400000,(int)!$config['live']]);
    $db->commit();
    respond(['id'=>$id]);
}

function listInvitations(): void {
    global $config;
    $items = [];
    $now = time()*1000;
    $rows = queryDb('SELECT id,kind,ref,email,phone,message,consent,sha256,created,expires,simulation,
        revoked,attempts,receipt,requested,mailed FROM invitations WHERE simulation=? ORDER BY created DESC,id DESC',
        [(int)!$config['live']]);
    foreach ($rows as $row) {
        $item = info($row) + array_intersect_key($row, array_flip(['ref','email','phone','message','mailed']));
        $item['status'] = statusOf($row,$now);
        $item['receipt'] = json_decode($row['receipt'] ?? 'null',true);
        if ($item['status']==='En attente') {
            $item['link'] = linkFor($row['id']);
            if (!$config['live'] && $row['requested'] && $row['requested']+300000>$now) {
                $item['testCode'] = otpFor($row['id'],(int)$row['requested']);
            }
        }
        $items[] = $item;
    }
    respond(['items'=>$items,'simulation'=>!$config['live']]);
}
