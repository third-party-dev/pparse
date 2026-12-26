import java.io.StringReader;
import java.nio.file.Files;
import java.nio.file.Path;
import weka.classifiers.Classifier;
import weka.classifiers.functions.Logistic;
import weka.classifiers.functions.SMO;
import weka.classifiers.trees.J48;
import weka.core.Instances;
import weka.core.SerializationHelper;

/**
 * Models and data written by Weka itself, on made-up numbers. With weka-stable 3.8.6 (Maven Central, GPL-3; it is not in this repository):
 *
 *   javac -cp weka-stable-3.8.6.jar -d OUT WekaFixtures.java
 *   java -cp weka-stable-3.8.6.jar:OUT WekaFixtures ../weka/made
 *
 * j48.model, smo.model and logistic.model are a classifier and the header of its training data, as the Explorer saves them; j48-only.model
 * is without the header, as the command line saves it; tiny.bsi is the data, of three kinds of attributes.
 */
public class WekaFixtures {
    public static void main(String[] args) throws Exception {
        var dir = Files.createDirectories(Path.of(args[0]));
        var text = new StringBuilder("@relation tiny\n@attribute width numeric\n@attribute 'the height' numeric\n@attribute colour {red,green,blue}\n@attribute class {left,right}\n@data\n");
        String[] colours = {"red", "green", "blue"};
        for (int i = 0; i < 24; i++) {
            boolean right = (i * 7) % 5 > 2;
            text.append((right ? 10 : 0) + i % 4).append(',').append(i * 0.25 - (right ? 1 : 0)).append(',');
            text.append(colours[i % 3]).append(',').append(right ? "right" : "left").append('\n');
        }
        var data = new Instances(new StringReader(text.toString()));
        data.setClassIndex(3);
        var header = new Instances(data, 0);
        Classifier[] made = {new J48(), new SMO(), new Logistic()};
        String[] names = {"j48", "smo", "logistic"};
        for (int i = 0; i < made.length; i++) {
            made[i].buildClassifier(data);
            SerializationHelper.writeAll(dir.resolve(names[i] + ".model").toString(), new Object[] {made[i], header});
        }
        SerializationHelper.write(dir.resolve("j48-only.model").toString(), made[0]);
        SerializationHelper.write(dir.resolve("tiny.bsi").toString(), data);
    }
}
