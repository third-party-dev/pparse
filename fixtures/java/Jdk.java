import java.io.*; import java.util.*;
/** Wrote jdk.ser: java Jdk.java jdk.ser */
public class Jdk { static class Node implements Serializable { private static final long serialVersionUID=1; double w=0.5; boolean on=true; char c='é'; long l=-7; float f=1.5f; byte b=-1; String name; Node next; double[] v={1,2.5}; int[][] m={{1,2},{},null}; }
 public static void main(String[] a) throws Exception { try(ObjectOutputStream o=new ObjectOutputStream(new FileOutputStream(a[0]))){
  Node n=new Node(); n.name="a\0b\uD83D\uDE00"; n.next=new Node(); n.next.name=n.name; n.next.next=n;
  ArrayList<Object> l=new ArrayList<>(List.of(1,2L,"x",n)); l.add(new Date(5)); l.add(new java.math.BigDecimal("1.25"));
  LinkedHashMap<String,Object> h=new LinkedHashMap<>(); h.put("k",l); h.put("big",new double[200]); h.put("bytes",new byte[]{1,2}); h.put("e",Thread.State.NEW);
  o.writeObject(h); o.writeInt(5); o.writeUTF("u"); o.reset(); o.writeObject("x".repeat(1500)); o.writeObject(new HashSet<>(List.of("z"))); o.writeObject(new Hashtable<>(Map.of("q",1))); } } }
