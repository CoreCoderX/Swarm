import androidx.graphics.shapes.CornerRounding;
import androidx.graphics.shapes.Cubic;
import androidx.graphics.shapes.Feature;
import androidx.graphics.shapes.Morph;
import androidx.graphics.shapes.PointTransformer;
import androidx.graphics.shapes.RoundedPolygon;
import androidx.graphics.shapes.RoundedPolygonKt;
import androidx.graphics.shapes.ShapesKt;

import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Generates reference geometry from the canonical Kotlin/Java graphics-shapes library
 * (androidx.graphics:graphics-shapes-android:1.1.0) for the T0.6 TypeScript port.
 *
 * The shape recipes mirror the seven Material 3 Expressive indeterminate loading-indicator
 * shapes plus circle and square from androidx.compose.material3.MaterialShapes
 * (androidx-main, fetched 2026-12-28). Compose types (Offset, Matrix) are replaced by
 * equivalent float math; the shape engine calls are the real library calls.
 *
 * Inputs (not committed; see spikes/m3e/README.md for download details):
 * - classes.jar extracted from graphics-shapes-android-1.1.0.aar
 * - kotlin-stdlib-2.0.21.jar and collection-jvm-1.5.0.jar from Maven Central
 *
 * Usage (Windows classpath separator shown; use ':' on other platforms):
 *   javac -cp "classes.jar;kotlin-stdlib-2.0.21.jar;collection-jvm-1.5.0.jar" \
 *       -d gen-out GenerateReference.java
 *   java -cp "gen-out;classes.jar;kotlin-stdlib-2.0.21.jar;collection-jvm-1.5.0.jar" \
 *       GenerateReference ../../../fixtures/m3e/reference.json
 */
public final class GenerateReference {
    private static Method packMethod;

    private record ClosedRounding(float radius, float smoothing) {
    }

    private record ShapePoint(float x, float y, ClosedRounding rounding) {
    }

    @FunctionalInterface
    private interface XForm {
        float[] apply(float x, float y);
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            throw new IllegalArgumentException("usage: GenerateReference <output.json>");
        }
        Class<?> pairClass = Class.forName("androidx.collection.FloatFloatPair");
        packMethod = pairClass.getMethod("constructor-impl", float.class, float.class);

        Map<String, RoundedPolygon> shapes = new LinkedHashMap<>();
        shapes.put("circle", ShapesKt.circle(RoundedPolygon.Companion, 10, 1f, 0f, 0f).normalized());
        shapes.put(
                "square",
                ShapesKt.rectangle(
                                RoundedPolygon.Companion,
                                1f,
                                1f,
                                new CornerRounding(0.3f, 0f),
                                null,
                                0f,
                                0f)
                        .normalized());
        RoundedPolygon oval =
                ShapesKt.circle(RoundedPolygon.Companion, 10, 1f, 0f, 0f)
                        .transformed(transformer(scale(1f, 0.64f)))
                        .transformed(transformer(rotate(-45f)));
        shapes.put("oval", oval.normalized());
        shapes.put(
                "pill",
                customPolygon(
                                List.of(
                                        new ShapePoint(0.961f, 0.039f, new ClosedRounding(0.426f, 0f)),
                                        new ShapePoint(1.001f, 0.428f, new ClosedRounding(0f, 0f)),
                                        new ShapePoint(1.000f, 0.609f, new ClosedRounding(1.000f, 0f))),
                                2,
                                true)
                        .normalized());
        shapes.put(
                "pentagon",
                customPolygon(
                                List.of(
                                        new ShapePoint(0.500f, -0.009f, new ClosedRounding(0.172f, 0f)),
                                        new ShapePoint(1.030f, 0.365f, new ClosedRounding(0.164f, 0f)),
                                        new ShapePoint(0.828f, 0.970f, new ClosedRounding(0.169f, 0f))),
                                1,
                                true)
                        .normalized());
        shapes.put(
                "sunny",
                ShapesKt.star(
                                RoundedPolygon.Companion,
                                8,
                                1f,
                                0.8f,
                                new CornerRounding(0.15f, 0f))
                        .normalized());
        shapes.put(
                "cookie4",
                customPolygon(
                                List.of(
                                        new ShapePoint(1.237f, 1.236f, new ClosedRounding(0.258f, 0f)),
                                        new ShapePoint(0.500f, 0.918f, new ClosedRounding(0.233f, 0f))),
                                4,
                                false)
                        .normalized());
        shapes.put(
                "cookie9",
                ShapesKt.star(
                                RoundedPolygon.Companion,
                                9,
                                1f,
                                0.8f,
                                new CornerRounding(0.5f, 0f))
                        .transformed(transformer(rotate(-90f)))
                        .normalized());
        shapes.put(
                "softBurst",
                customPolygon(
                                List.of(
                                        new ShapePoint(0.193f, 0.277f, new ClosedRounding(0.053f, 0f)),
                                        new ShapePoint(0.176f, 0.055f, new ClosedRounding(0.053f, 0f))),
                                10,
                                false)
                        .normalized());

        String[][] morphs = {
            {"softBurst", "cookie9"},
            {"cookie9", "pentagon"},
            {"pentagon", "pill"},
            {"pill", "sunny"},
            {"sunny", "cookie4"},
            {"cookie4", "oval"},
            {"oval", "softBurst"},
            {"circle", "softBurst"},
        };
        float[] samples = {0f, 0.25f, 0.5f, 0.75f, 1f};

        StringBuilder out = new StringBuilder(512 * 1024);
        out.append("{\n");
        out.append("  \"source\": {\n");
        out.append("    \"library\": \"androidx.graphics:graphics-shapes-android:1.1.0\",\n");
        out.append("    \"shapes\": \"androidx.compose.material3.MaterialShapes (androidx-main, fetched 2026-12-28)\",\n");
        out.append("    \"generator\": \"spikes/m3e/reference/GenerateReference.java\",\n");
        out.append("    \"coordinateSpace\": \"normalized (0..1 bounds, centered)\"\n");
        out.append("  },\n");
        out.append("  \"shapes\": {\n");
        int si = 0;
        for (Map.Entry<String, RoundedPolygon> entry : shapes.entrySet()) {
            if (si++ > 0) {
                out.append(",\n");
            }
            appendShape(out, entry.getKey(), entry.getValue());
        }
        out.append("\n  },\n");
        out.append("  \"morphs\": [\n");
        for (int mi = 0; mi < morphs.length; mi++) {
            String from = morphs[mi][0];
            String to = morphs[mi][1];
            Morph morph = new Morph(shapes.get(from), shapes.get(to));
            if (mi > 0) {
                out.append(",\n");
            }
            out.append("    {\n");
            out.append("      \"from\": ").append(quote(from)).append(",\n");
            out.append("      \"to\": ").append(quote(to)).append(",\n");
            out.append("      \"samples\": [\n");
            for (int ti = 0; ti < samples.length; ti++) {
                float t = samples[ti];
                out.append("        {\"t\": ").append(Float.toString(t)).append(", \"cubics\": ");
                appendCubics(out, morph.asCubics(t));
                out.append("}");
                out.append(ti + 1 < samples.length ? ",\n" : "\n");
            }
            out.append("      ]\n");
            out.append("    }");
        }
        out.append("\n  ]\n");
        out.append("}\n");

        Files.writeString(Path.of(args[0]), out.toString(), StandardCharsets.UTF_8);
        System.out.println(
                "wrote " + args[0] + ": " + shapes.size() + " shapes, " + morphs.length + " morphs");
    }

    private static void appendShape(StringBuilder out, String name, RoundedPolygon polygon) {
        out.append("    ").append(quote(name)).append(": {\n");
        out.append("      \"center\": [").append(num(polygon.getCenterX())).append(", ").append(num(polygon.getCenterY())).append("],\n");
        out.append("      \"bounds\": ").append(floats(polygon.calculateBounds(new float[4], true))).append(",\n");
        out.append("      \"maxBounds\": ").append(floats(polygon.calculateMaxBounds(new float[4]))).append(",\n");
        out.append("      \"features\": [\n");
        List<Feature> features = polygon.getFeatures();
        for (int fi = 0; fi < features.size(); fi++) {
            Feature feature = features.get(fi);
            boolean corner = feature instanceof Feature.Corner;
            out.append("        {\"type\": ").append(quote(corner ? "corner" : "edge"));
            out.append(", \"convex\": ").append(feature.isConvexCorner());
            out.append(", \"cubics\": ");
            appendCubics(out, feature.getCubics());
            out.append("}").append(fi + 1 < features.size() ? ",\n" : "\n");
        }
        out.append("      ],\n");
        out.append("      \"cubics\": ");
        appendCubics(out, polygon.getCubics());
        out.append("\n    }");
    }

    private static void appendCubics(StringBuilder out, List<Cubic> cubics) {
        out.append("[");
        for (int i = 0; i < cubics.size(); i++) {
            if (i > 0) {
                out.append(", ");
            }
            Cubic c = cubics.get(i);
            out.append("[");
            out.append(num(c.getAnchor0X())).append(", ").append(num(c.getAnchor0Y())).append(", ");
            out.append(num(c.getControl0X())).append(", ").append(num(c.getControl0Y())).append(", ");
            out.append(num(c.getControl1X())).append(", ").append(num(c.getControl1Y())).append(", ");
            out.append(num(c.getAnchor1X())).append(", ").append(num(c.getAnchor1Y()));
            out.append("]");
        }
        out.append("]");
    }

    private static String floats(float[] values) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            if (i > 0) {
                sb.append(", ");
            }
            sb.append(num(values[i]));
        }
        return sb.append("]").toString();
    }

    private static String num(float value) {
        if (Float.isNaN(value) || Float.isInfinite(value)) {
            throw new IllegalStateException("non-finite coordinate");
        }
        return Float.toString(value);
    }

    private static String quote(String value) {
        return "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }

    private static long pack(float first, float second) throws Exception {
        Object result = packMethod.invoke(null, first, second);
        if (result instanceof Long packed) {
            return packed;
        }
        throw new IllegalStateException("unexpected FloatFloatPair result");
    }

    private static PointTransformer transformer(XForm form) {
        ClassLoader loader = GenerateReference.class.getClassLoader();
        return (PointTransformer)
                Proxy.newProxyInstance(
                        loader,
                        new Class<?>[] {PointTransformer.class},
                        (proxy, method, args) -> {
                            if (method.getDeclaringClass() == Object.class) {
                                return switch (method.getName()) {
                                    case "toString" -> "GenerateReference$PointTransformer";
                                    case "hashCode" -> System.identityHashCode(proxy);
                                    case "equals" -> proxy == args[0];
                                    default -> throw new UnsupportedOperationException(method.getName());
                                };
                            }
                            float[] result = form.apply((Float) args[0], (Float) args[1]);
                            return pack(result[0], result[1]);
                        });
    }

    private static XForm scale(float sx, float sy) {
        return (x, y) -> new float[] {x * sx, y * sy};
    }

    private static XForm rotate(float degrees) {
        double radians = Math.toRadians(degrees);
        float cos = (float) Math.cos(radians);
        float sin = (float) Math.sin(radians);
        return (x, y) -> new float[] {x * cos - y * sin, x * sin + y * cos};
    }

    private static RoundedPolygon customPolygon(
            List<ShapePoint> points, int reps, boolean mirroring) {
        List<ShapePoint> actual = doRepeat(points, reps, 0.5f, 0.5f, mirroring);
        float[] vertices = new float[actual.size() * 2];
        List<CornerRounding> roundings = new ArrayList<>(actual.size());
        for (int i = 0; i < actual.size(); i++) {
            ShapePoint point = actual.get(i);
            vertices[i * 2] = point.x();
            vertices[i * 2 + 1] = point.y();
            roundings.add(new CornerRounding(point.rounding().radius(), point.rounding().smoothing()));
        }
        return RoundedPolygonKt.RoundedPolygon(
                vertices, CornerRounding.Unrounded, roundings, 0.5f, 0.5f);
    }

    private static List<ShapePoint> doRepeat(
            List<ShapePoint> points, int reps, float cx, float cy, boolean mirroring) {
        List<ShapePoint> result = new ArrayList<>();
        if (mirroring) {
            int n = points.size();
            float[] angles = new float[n];
            float[] distances = new float[n];
            for (int i = 0; i < n; i++) {
                ShapePoint point = points.get(i);
                float dx = point.x() - cx;
                float dy = point.y() - cy;
                angles[i] = (float) Math.toDegrees(Math.atan2(dy, dx));
                distances[i] = (float) Math.sqrt(dx * dx + dy * dy);
            }
            int actualReps = reps * 2;
            float sectionAngle = 360f / actualReps;
            for (int it = 0; it < actualReps; it++) {
                for (int index = 0; index < n; index++) {
                    int i = (it % 2 == 0) ? index : n - 1 - index;
                    if (i > 0 || it % 2 == 0) {
                        float raw =
                                sectionAngle * it
                                        + (it % 2 == 0
                                                ? angles[i]
                                                : sectionAngle - angles[i] + 2 * angles[0]);
                        double a = Math.toRadians(raw);
                        float cos = (float) Math.cos(a);
                        float sin = (float) Math.sin(a);
                        float fx = cos * distances[i] + cx;
                        float fy = sin * distances[i] + cy;
                        result.add(new ShapePoint(fx, fy, points.get(i).rounding()));
                    }
                }
            }
        } else {
            int np = points.size();
            for (int k = 0; k < np * reps; k++) {
                ShapePoint point = points.get(k % np);
                float angle = (float) (k / np) * 360f / reps;
                double a = Math.toRadians(angle);
                float cos = (float) Math.cos(a);
                float sin = (float) Math.sin(a);
                float ox = point.x() - cx;
                float oy = point.y() - cy;
                float fx = ox * cos - oy * sin + cx;
                float fy = ox * sin + oy * cos + cy;
                result.add(new ShapePoint(fx, fy, point.rounding()));
            }
        }
        return result;
    }
}
