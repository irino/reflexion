import yaml, copy

# WARNING (PP-04, 2026-12-08): PyYAML's safe_load follows YAML 1.1 and
# silently converts the fork spec's unquoted yes/no/on/off enum values
# to booleans; the dump below then writes them back as true/false under
# `type: string`. That round-trip is how the golden master acquired its
# YAML-contaminated enums. The golden master has since been cleaned by
# hand (see docs/golden-master-decisions.md, PP-04); do NOT regenerate
# it with this script without switching the load/dump to a YAML 1.2
# loader first, or the contamination returns.

SRC = '/home/hatch/workspace/reflexion/reference/openapi-aikonlee-0fc7616.yaml'
DST = '/home/hatch/workspace/reflexion/reference/golden-master.yaml'

with open(SRC) as f:
    spec = yaml.safe_load(f)

HDR = {'$ref': '#/components/headers/RefreshJWT'}
ERR = lambda desc: {'description': desc, 'content': {'application/json': {'schema': {'$ref': '#/components/schemas/Error'}}}}

# 1-2. info
spec['info']['version'] = '6.5.1-reflexion.1'
spec['info']['description'] = (
    'reflexion golden master. Derived from the aikonlee/fleximanage OpenAPI '
    '(v6.5.1, commit 0fc7616) on 2026-11-29, corrected against measured '
    'behaviour of the official v6.3.37 and aikonlee v6.5.1 backends '
    '(see golden-master-diffs.md and golden-master-decisions.md).\n\n'
    'Global notes:\n'
    '- Authenticated responses may carry a Refresh-JWT header with a rotated '
    'JWT. An empty Refresh-JWT value means no rotation happened; clients MUST '
    'ignore empty values, and servers MUST NOT send the header when empty.\n'
    '- Successful DELETE responses may have an empty body even where a '
    'schema is declared; clients must treat an empty 2xx body as null.\n'
    '- User API authentication is JWT (Bearer). An APIKEY header alone does '
    'not authenticate user endpoints (measured: 401, same as unauthenticated), '
    'despite the per-operation apiKey/bearerAuth OR declaration inherited from '
    'upstream.\n'
    '- Login and registration require a Cloudflare Turnstile token in the '
    '`captcha` field when the server enforces it. Servers publish their '
    'policy at GET /public/config (captchaSiteKey / captchaEnforced); '
    'clients fetch it before rendering the form (decision revised '
    '2026-11-29: captcha support is implemented, not deferred).'
)

# 3. Refresh-JWT header component
spec['components'].setdefault('headers', {})['RefreshJWT'] = {
    'description': 'Rotated JWT. Present when the server rotated the token; an empty value must be ignored.',
    'schema': {'type': 'string'},
}

# 4. header refs on org/account select + org create (201 responses)
for path in ('/organizations', '/organizations/select', '/accounts/select'):
    resp = spec['paths'][path]['post']['responses'].get('201')
    if resp is not None:
        resp.setdefault('headers', {})['Refresh-JWT'] = copy.deepcopy(HDR)

# 5. users auth paths (absent from both upstream specs; measured behaviour)
def json_body(schema_ref):
    return {'content': {'application/json': {'schema': {'$ref': schema_ref}}}, 'required': True}

spec['paths']['/users/login'] = {'post': {
    'operationId': 'usersLoginPOST',
    'summary': 'Log in with username (e-mail) and password',
    'description': 'Not present in the upstream OpenAPI; added from measured behaviour. '
                   'The JWT is returned in the Refresh-JWT response header; the body '
                   'carries the user name and status. No captcha token is required '
                   '(decision 2026-11-29).',
    'requestBody': json_body('#/components/schemas/LoginRequest'),
    'responses': {
        '200': {'description': 'Logged in',
                'headers': {'Refresh-JWT': copy.deepcopy(HDR)},
                'content': {'application/json': {'schema': {'$ref': '#/components/schemas/LoginResponse'}}}},
        '401': ERR('Unauthorized'),
        '500': ERR('Internal server error'),
    },
    'security': [],
    'tags': ['users'],
}}
spec['paths']['/users/register'] = {'post': {
    'operationId': 'usersRegisterPOST',
    'summary': 'Register a new account and its first user',
    'description': 'Not present in the upstream OpenAPI; added from measured behaviour. '
                   'Sends a verification e-mail; the account becomes usable after '
                   'POST /users/verify-account. No captcha token is required '
                   '(decision 2026-11-29).',
    'requestBody': json_body('#/components/schemas/RegisterRequest'),
    'responses': {
        '200': {'description': 'Registered; verification e-mail sent'},
        '400': ERR('Bad request'),
        '401': ERR('Unauthorized'),
        '500': ERR('Internal server error'),
    },
    'security': [],
    'tags': ['users'],
}}
spec['paths']['/users/verify-account'] = {'post': {
    'operationId': 'usersVerifyAccountPOST',
    'summary': 'Verify a registered account from the e-mail link parameters',
    'description': 'The verification e-mail links to verify-account?id=<userId>&t=<token>; '
                   'the client posts those values here as {id, token}.',
    'requestBody': json_body('#/components/schemas/VerifyAccountRequest'),
    'responses': {
        '200': {'description': 'Account verified'},
        '400': ERR('Bad request'),
        '500': ERR('Internal server error'),
    },
    'security': [],
    'tags': ['users'],
}}

# 6. new schemas
sch = spec['components']['schemas']
sch['RegisterRequest'] = {
    'type': 'object',
    'description': 'Registration payload. The required set and the field patterns '
                   'follow the aikonlee fork account model (decision 2026-11-29: '
                   'the fork validation is adopted in full, including companySize, '
                   'serviceType, numberSites and the 2-letter country; see '
                   'golden-master-diffs.md item 21).',
    'properties': {
        'email': {'type': 'string', 'format': 'email'},
        'password': {'type': 'string'},
        'userFirstName': {'type': 'string'},
        'userLastName': {'type': 'string'},
        'userJobTitle': {'type': 'string'},
        'userPhoneNumber': {'type': 'string'},
        'accountName': {'type': 'string'},
        'country': {'type': 'string', 'minLength': 2, 'maxLength': 2,
                    'pattern': '^[a-zA-Z]{2}$'},
        'companySize': {'type': 'string', 'minLength': 2, 'maxLength': 15,
                        'pattern': '^[0-9 +-]{1,10}$'},
        'serviceType': {'type': 'string', 'minLength': 2, 'maxLength': 20,
                        'pattern': '^[a-zA-Z0-9 -]{1,20}$'},
        'numberSites': {
            'description': 'Wire name of the site count. The fork register '
                           'route reads req.body.numberSites and maps it to '
                           'the account model field numSites (a digit string); '
                           'an integer is cast to that string by the model '
                           'layer. The legacy name numSites is not read by '
                           'the fork route (decision revised 2026-12-03).',
            'anyOf': [{'type': 'integer', 'minimum': 0},
                      {'type': 'string', 'minLength': 1, 'maxLength': 10,
                       'pattern': '^[0-9]{1,10}$'}]},
    },
    'required': ['email', 'password', 'userFirstName', 'userLastName',
                 'userJobTitle', 'accountName', 'country', 'companySize',
                 'serviceType', 'numberSites'],
}
sch['VerifyAccountRequest'] = {
    'type': 'object',
    'properties': {'id': {'type': 'string'}, 'token': {'type': 'string'}},
    'required': ['id', 'token'],
}

# 6b. LoginResponse: measured body is {name, status}, not the upstream {username}
sch_login = spec['components']['schemas']['LoginResponse']
sch_login['properties'] = {'name': {'type': 'string'}, 'status': {'type': 'string'}}
sch_login['description'] = 'Measured login response body: {"name": ..., "status": "logged in"}. The JWT itself is in the Refresh-JWT header.'

# 6c. captcha support (decision revised 2026-11-29) + public config endpoint
captcha_prop = {
    'type': 'string',
    'description': 'Cloudflare Turnstile token. Required server-side only when '
                   'the server enforces a captcha (see GET /public/config); '
                   'omitted otherwise.',
}
spec['components']['schemas']['LoginRequest']['properties']['captcha'] = dict(captcha_prop)
sch['RegisterRequest']['properties']['captcha'] = dict(captcha_prop)
spec['paths']['/public/config'] = {'get': {
    'operationId': 'publicConfigGET',
    'summary': 'Public server configuration for the login/registration forms',
    'description': 'Served without authentication. Added by the aikonlee fork; '
                   'the official backend has no such endpoint, and clients treat '
                   'a failed fetch as "captcha not enforced".',
    'responses': {
        '200': {'description': 'Public configuration',
                'content': {'application/json': {'schema': {
                    'type': 'object',
                    'properties': {
                        'captchaSiteKey': {'type': 'string'},
                        'captchaEnforced': {'type': 'boolean'},
                    }}}}},
    },
    'security': [],
    'tags': ['public'],
}}

# 7. AccessTokenRequest required (measured item 19)
sch['AccessTokenRequest']['required'] = ['accessKeyPermissionTo', 'accessKeyRole', 'accessKeyEntity']

# 8. Member: measured flat key user_mfa_enabled
sch['Member']['properties']['user_mfa_enabled'] = {'type': 'boolean'}

# 9-11. description notes
nc = spec['paths']['/notificationsConf']['get']
nc['description'] = (nc.get('description') or '') + \
    ' Measured behaviour: one of the org, account or group query parameters is required; omitting all three returns 400.'
tg = spec['paths']['/tunnels']['get']
tg['description'] = (tg.get('description') or '') + \
    ' Measured behaviour: returns only tunnels with isActive=true of the current default organization; deviceA/deviceB are populated device documents and dynamic fields such as interfaceADetails and tunnelStatusA are added.'
tp = spec['paths']['/tokens']['post']
tp['description'] = (tp.get('description') or '') + \
    ' Measured behaviour: the token value is generated by the server; a client-sent token value is discarded.'

with open(DST, 'w') as f:
    yaml.dump(spec, f, default_flow_style=False, sort_keys=False, width=120, allow_unicode=True)

# verify
gm = yaml.safe_load(open(DST))
n_ops = sum(1 for p in gm['paths'].values() for m in p if not m.startswith('x-') and m != 'parameters')
print("golden master ops:", n_ops, "| paths:", len(gm['paths']), "| schemas:", len(gm['components']['schemas']))
