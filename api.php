<?php
declare(strict_types=1);
ini_set('display_errors','0');
header('Cache-Control: no-store');
header('X-Content-Type-Options: nosniff');
require __DIR__.'/backend/model.php';
require __DIR__.'/backend/delivery.php';

function fail(string $message, int $status=400): never {
    global $db;
    if (isset($db) && $db->inTransaction()) $db->rollBack();
    http_response_code($status);
    header('Content-Type: text/plain; charset=utf-8');
    exit($message);
}

function respond(array $value, int $status=200): never {
    http_response_code($status);
    header('Content-Type: application/json');
    exit(json_encode($value,JSON_THROW_ON_ERROR));
}

set_exception_handler(static function(Throwable $e): void {
    fail('Service indisponible. Vérifiez la configuration du serveur.',503);
});

$path = dirname(__DIR__).'/signdoc-private.php';
if (!is_file($path)) fail('Configuration SignDoc absente.',503);
$config = require $path;
if (!preg_match('~^https://[a-z0-9.-]+$~D', $config['origin'] ?? '')
    || !preg_match('/^[a-f0-9]{64}$/D', $config['key'] ?? '')
    || !preg_match('/^[a-f0-9]{64}$/D', $config['admin_hash'] ?? '')
    || !is_bool($config['live'] ?? null)) fail('Configuration incomplète.',503);
if ($_SERVER['REQUEST_METHOD']!=='POST' || ($_SERVER['HTTP_ORIGIN'] ?? '')!==$config['origin']
    || ($_SERVER['HTTP_HOST'] ?? '')!==parse_url($config['origin'],PHP_URL_HOST)) fail('Accès refusé.',403);

$route = field($_GET,'route');
$token = $_SERVER['HTTP_X_SIGNDOC'] ?? '';
$staff = str_starts_with($route,'admin/');
if ($staff) {
    if (!$token || !hash_equals($config['admin_hash'],hash('sha256',$token))) fail('Lien atelier invalide.',403);
} else {
    if (!preg_match('/^([a-f0-9]{64})\.([a-f0-9]{64})$/D',$token,$parts)
        || !hash_equals(mac('link:'.$parts[1]),$parts[2])) fail('Lien invalide.',403);
    $id = $parts[1];
}
$db = new PDO($config['dsn'],$config['user'],$config['password'],[
    PDO::ATTR_ERRMODE=>PDO::ERRMODE_EXCEPTION, PDO::ATTR_EMULATE_PREPARES=>false,
    PDO::ATTR_DEFAULT_FETCH_MODE=>PDO::FETCH_ASSOC
]);
if ($route==='admin/create') createInvitation();
if ($route==='admin/list') listInvitations();
if (!in_array($route,['admin/revoke','admin/send','otp','sign','info','pdf'],true)) fail('Route inconnue.',404);
$raw = file_get_contents('php://input',false,null,0,8193);
if (strlen($raw)>8192) fail('Requête trop volumineuse.',413);
$input = json_decode($raw,true);
if (!is_array($input)) $input=[];
if ($staff) $id = field($input,'id');

$db->beginTransaction();
$row = queryDb('SELECT id,kind,ref,email,phone,message,consent,sha256,created,expires,simulation,
    revoked,receipt,requested,attempts,sends,mailed FROM invitations WHERE id=? AND simulation=? FOR UPDATE',
    [$id,(int)!$config['live']])->fetch();
$now = time()*1000;
if (!$row || statusOf($row,$now)!=='En attente') fail('Invitation indisponible, expirée ou déjà utilisée.',410);

switch ($route) {
    case 'admin/revoke':
        queryDb('UPDATE invitations SET revoked=?, active_key=NULL WHERE id=?',[$now,$id]);
        break;
    case 'admin/send':
        if (!$config['live'] || $row['mailed']) fail('Envoi indisponible ou déjà effectué.',409);
        sendMail($config['smtp'],$row,linkFor($id));
        queryDb('UPDATE invitations SET mailed=? WHERE id=?',[$now,$id]);
        break;
    case 'info':
        $db->commit();
        respond(info($row));
    case 'pdf':
        $pdf = queryDb('SELECT pdf FROM invitations WHERE id=?',[$id])->fetchColumn();
        $db->commit();
        if (!hash_equals($row['sha256'],hash('sha256',$pdf))) fail('Document incohérent.',409);
        header('Content-Type: application/pdf');
        exit($pdf);
    case 'otp':
        if ($row['sends']>=4 || $now-$row['requested']<60000) fail('Un code par minute, quatre maximum.',429);
        $code = otpFor($id,$now);
        queryDb('UPDATE invitations SET requested=?, sends=sends+1 WHERE id=?',[$now,$id]);
        if ($config['live']) sendSms($config['sms'],$row['phone'],$code);
        break;
    case 'sign':
        $name = field($input,'name');
        if (mb_strlen($name)<3 || mb_strlen($name)>120 || ($input['consent'] ?? '')!==$row['consent']
            || ($input['sha256'] ?? '')!==$row['sha256']) fail('Vérifiez le nom, le document et votre accord.');
        if (!$row['requested'] || $now-$row['requested']>=300000) fail('Demandez un nouveau code.');
        if (!hash_equals(otpFor($id,(int)$row['requested']),field($input,'code'))) {
            queryDb('UPDATE invitations SET attempts=attempts+1 WHERE id=?',[$id]);
            $db->commit();
            fail('Code incorrect.');
        }
        $receipt = info($row)+['ref'=>$row['ref'],'name'=>$name,'recipient'=>$row['phone'],
            'otpRequested'=>(int)$row['requested'],'signedAt'=>$now,'channel'=>$config['live']?'SMS':'simulation'];
        $receipt['hmac'] = mac('receipt:'.json_encode($receipt,JSON_THROW_ON_ERROR));
        queryDb('UPDATE invitations SET receipt=?, active_key=NULL WHERE id=?',[json_encode($receipt,JSON_THROW_ON_ERROR),$id]);
        $db->commit();
        respond($receipt);
}
$db->commit();
respond(['simulation'=>!$config['live']]);
