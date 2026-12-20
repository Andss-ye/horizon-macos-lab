# Línea base de Horizon en macOS

- Fecha (UTC): 2026-12-20T21:09:39.396123+00:00
- Equipo: VirtualMac2,1
- Horizonte: `commit no registrado`
- Condiciones: `{"scenario": "standard", "seed": "1234", "render_distance": 16, "simulation_distance": 12, "window": [1280, 720], "vsync": false, "offscreen": true, "repeats": 1, "warmup_s": 2.0, "power": "ac", "load_avg_1m": 3.52}`

| Escena | FPS | 1% low | 0,1% low | p50 ms | p95 ms | p99 ms | Máx. ms | Cuadros ≥ 33,33 / 50 / 100 ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| village | 786.457 | 95.668 | 18.46 | 1.069 | 2.111 | 3.726 | 358.037 | 2 / 2 / 1 |
| forest | 558.754 | 350.694 | 236.728 | 1.763 | 2.033 | 2.273 | 8.151 | 0 / 0 / 0 |
| ocean | 701.23 | 457.885 | 300.29 | 1.408 | 1.676 | 1.834 | 4.67 | 0 / 0 / 0 |
| mountain | 553.837 | 235.522 | 131.611 | 1.767 | 2.106 | 2.941 | 10.773 | 0 / 0 / 0 |
| **Total** | 650.057 | 284.942 | 171.772 | 1.502 | 1.982 | 2.694 | 358.037 | 2 / 2 / 1 |

El total usa cuadros/segundo para FPS, y los lows y percentiles son medias de los bloques; no son percentiles globales reconstruidos. El máximo es el mayor cuadro registrado.

## Telemetría durante la ejecución

- Estado de potencia: `unavailable_in_vm`.
- Potencia media (W): cpu_w: no medido, gpu_w: no medido, ane_w: no medido, package_w: no medido, combined_w: no medido
- Utilización media (%): horizon_cpu_pct: 181.841, system_gpu_pct: no medido
- Presión térmica (muestras): nominal: 81
- Temperatura (°C): no medida. La presión térmica no es una temperatura.
