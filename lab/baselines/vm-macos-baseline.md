# Línea base de Horizon en macOS

- Fecha (UTC): 2026-12-20T21:56:13.585032+00:00
- Equipo: VirtualMac2,1
- Horizonte: `commit no registrado`
- Condiciones: `{"scenario": "standard", "seed": "1234", "render_distance": 16, "simulation_distance": 12, "window": [1280, 720], "vsync": false, "offscreen": true, "repeats": 1, "warmup_s": 2.0, "power": "ac", "backend": "metal"}`
- Ejecuciones independientes: 7; telemetría: `between_runs`.

Cada celda muestra mediana [mín.–máx.]; CV (desviación muestral / media). El máximo por cuadro se calcula primero dentro de cada ejecución.

| Escena | FPS | 1% low | 0,1% low | p50 ms | p95 ms | p99 ms | Máx. ms | Cuadros ≥ 33,33 / 50 / 100 ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| village | 926.378 [899.472–937.855]; CV 1.608% | 382.272 [194.938–513.221]; CV 28.977% | 172.751 [45.675–260.138]; CV 40.944% | 1.055 [1.053–1.058]; CV 0.163% | 1.206 [1.171–1.423]; CV 6.937% | 1.765 [1.401–2.437]; CV 19.28% | 9.039 [5.583–58.009]; CV 117.752% | 0 [0–2]; CV 264.575% / 0 [0–2]; CV 264.575% / 0 [0–0]; CV — |
| forest | 562.174 [560.912–564.061]; CV 0.224% | 408.719 [314.705–429.788]; CV 10.562% | 214.516 [158.215–305.208]; CV 27.555% | 1.755 [1.748–1.761]; CV 0.273% | 1.99 [1.977–2.008]; CV 0.572% | 2.117 [2.086–2.267]; CV 2.904% | 9.385 [3.913–11.976]; CV 45.175% | 0 [0–0]; CV — / 0 [0–0]; CV — / 0 [0–0]; CV — |
| ocean | 702.079 [696.27–703.403]; CV 0.343% | 433.539 [329.503–514.751]; CV 14.977% | 276.039 [121.312–407.045]; CV 36.093% | 1.409 [1.407–1.416]; CV 0.212% | 1.679 [1.663–1.692]; CV 0.755% | 1.825 [1.791–1.887]; CV 2.181% | 4.969 [3.391–20.248]; CV 80.268% | 0 [0–0]; CV — / 0 [0–0]; CV — / 0 [0–0]; CV — |
| mountain | 560.32 [546.709–562.056]; CV 1.166% | 286.239 [139.601–362.971]; CV 33.767% | 133.101 [29.243–217.493]; CV 57.147% | 1.764 [1.76–1.773]; CV 0.244% | 2.064 [2.049–2.073]; CV 0.437% | 2.329 [2.169–2.624]; CV 7.213% | 10.57 [6.462–63.895]; CV 100.68% | 0 [0–3]; CV 170.783% / 0 [0–3]; CV 264.575% / 0 [0–0]; CV — |
| **Total** | 687.393 [676.632–689.54]; CV 0.706% | 393.792 [291.399–410.339]; CV 13.371% | 221.613 [127.095–239.828]; CV 22.851% | 1.496 [1.494–1.498]; CV 0.09% | 1.736 [1.72–1.789]; CV 1.29% | 1.994 [1.877–2.258]; CV 6.708% | 13.272 [9.627–63.895]; CV 79.32% | 0 [0–3]; CV 128.087% / 0 [0–3]; CV 175.499% / 0 [0–0]; CV — |

El total usa cuadros/segundo para FPS, y los lows y percentiles son medias de los bloques; no son percentiles globales reconstruidos.

| Ejecución | Carga media inicial (1 min) | 1% low total | 1% low Aldea | Peor cuadro Aldea (ms) |
|---|---:|---:|---:|---:|
| 1 | 3.55 | 291.399 | 279.764 | 10.926 |
| 2 | 3.13 | 405.904 | 440.41 | 5.583 |
| 3 | 3.7 | 397.536 | 513.221 | 9.039 |
| 4 | 3.49 | 346.408 | 351.149 | 8.772 |
| 5 | 4.53 | 393.792 | 439.43 | 7.141 |
| 6 | 4.69 | 310.908 | 194.938 | 58.009 |
| 7 | 4.96 | 410.339 | 382.272 | 11.663 |

## Telemetría durante la ejecución

- Estado de potencia: `unavailable_in_vm`.
- Potencia media (W): cpu_w: no medido, gpu_w: no medido, ane_w: no medido, package_w: no medido, combined_w: no medido
- Utilización media (%): horizon_cpu_pct: no medido, system_gpu_pct: no medido
- Presión térmica (muestras): nominal: 14
- Temperatura (°C): no medida. La presión térmica no es una temperatura.
