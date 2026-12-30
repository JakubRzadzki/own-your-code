SELECT id
FROM {{ ref('users') }}
WHERE day = '{{ ds }}'
AND DATE_FORMAT(day, '%x-%v') = '2026-52'
